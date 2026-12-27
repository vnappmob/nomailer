<script setup lang="ts">
/** The frame of the window of a Word, Excel or PowerPoint file (card ux-142, D120): title bar, commands, notices, Find, the file and the foot. */
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch, type Component } from "vue";
import LinkChip from "../src/lib/LinkChip.svelte";
import LinkWarning from "../src/lib/LinkWarning.svelte";
import { showLinks } from "../src/lib/mailLinks";
import { needsNoAppDialog } from "../src/lib/officeFiles";
import OfficeNoApp from "../src/lib/OfficeNoApp.svelte";
import { installFontNames } from "./fontNames";
import { drawingEnded, installDrawLimit, resetDrawing } from "./drawLimit";
import FindBar from "./FindBar.vue";
import Foot from "./Foot.vue";
import Glyph from "./Glyph.vue";
import { isFailure, open, shell, watchReader, type Failure, type Format, type Opened } from "./host";
import { MAC } from "./parts";
import { NOTICES, stateOf, type State } from "./states";
import type { OfficeLink } from "./shell/types";
import SveltePart from "./SveltePart.vue";
import { installTextWidths } from "./textWidths";
import { nextZoom, type View } from "./view";

// One view per window: the other two are never loaded.
const VIEWS: Record<Format, Component> = {
  xlsx: defineAsyncComponent(() => import("./SheetView.vue")),
  docx: defineAsyncComponent(() => import("./WordView.vue")),
  pptx: defineAsyncComponent(() => import("./SlidesView.vue")),
};
/** A file that opens faster shows no loading text. */
const LOADING_MS = 180;
/** Below this width: icons only, no column of slides (screen `office-narrow`). */
const NARROW = 720;

const name = ref("");
const file = shallowRef<Opened | null>(null);
const simplified = ref(false);
const failed = shallowRef<State | null>(null);
const slow = ref(false);
const said = ref("");
const attempt = ref(0);
const view = useTemplateRef<View>("view");
const content = useTemplateRef<HTMLElement>("content");
const findBar = useTemplateRef<InstanceType<typeof FindBar>>("findBar");
const finding = ref(false);
/** The view has something to find in and to zoom. */
const shown = computed(() => (!failed.value && view.value && (view.value.sheets.length || view.value.place) ? view.value : null));

const width = ref(window.innerWidth);
const narrow = computed(() => width.value < NARROW);
const onResize = () => (width.value = window.innerWidth);

const TOO_LARGE: Failure = { kind: "failed", code: "too_large", message: "" };
function fail(why: Failure) {
  // What fails after a drawing was ended fails for that.
  failed.value = stateOf(drawingEnded() ? TOO_LARGE : why);
  finding.value = false;
  performance.mark("office-content");
}

installDrawLimit(() => fail(TOO_LARGE));
installTextWidths();
installFontNames();

let timer = 0;
async function start() {
  resetDrawing();
  failed.value = null;
  file.value = null;
  slow.value = false;
  attempt.value++;
  clearTimeout(timer);
  timer = window.setTimeout(() => (slow.value = true), LOADING_MS);
  try {
    const opened = await open();
    name.value = document.title = opened.name;
    simplified.value = opened.simplified;
    file.value = opened;
  } catch (e) {
    fail(isFailure(e) ? e : { kind: "failed", code: "internal", message: String(e) });
  }
}
watch(
  () => !!shown.value,
  (now) => {
    if (!now) return;
    clearTimeout(timer);
    // The keys that scroll and move work at once.
    if (document.activeElement === document.body) view.value?.focus();
  },
  { flush: "post" },
);
const loading = computed(() => slow.value && !failed.value && !shown.value);

// ---- commands ----------------------------------------------------------------

const noApp = ref(false);
const busy = ref(false);
async function save(outside: boolean) {
  if (busy.value) return;
  busy.value = true;
  said.value = "";
  try {
    await shell.save(outside);
  } catch (e) {
    if (outside && needsNoAppDialog(name.value, String(e))) noApp.value = true;
    else said.value = e instanceof Error ? e.message : String(e);
  } finally {
    busy.value = false;
  }
}

async function openFind() {
  if (!shown.value) return;
  if (!finding.value) {
    shown.value.openFind();
    finding.value = true;
    await nextTick();
  }
  findBar.value?.focus();
}
function closeFind() {
  if (!finding.value) return;
  finding.value = false;
  view.value?.closeFind();
  view.value?.focus();
}

// ---- links of cells ----------------------------------------------------------

const hovered = shallowRef<{ link: string; at: DOMRect } | null>(null);
const warning = shallowRef<OfficeLink | null>(null);
let pointer = { x: 0, y: 0 };
let asked = 0;
let forget = () => {};
/** The core's answer for a link and the text of its cell; the same link is asked about once. */
const known = new Map<string, Promise<OfficeLink | null>>();
function about(url: string, text: string) {
  const key = `${url}\n${text}`;
  let answer = known.get(key);
  if (!answer) known.set(key, (answer = shell.link(url, text).catch(() => null)));
  return answer;
}
async function onHover(url: string | null, text: string) {
  const mine = ++asked;
  if (!url) return void (hovered.value = null);
  const link = await about(url, text);
  if (mine !== asked) return;
  forget();
  forget = showLinks(link ? [link] : []);
  hovered.value = { link: link?.href ?? url, at: new DOMRect(pointer.x, pointer.y, 1, 1) };
}
async function onLink(url: string, text: string, covered: boolean) {
  const link = await about(url, text);
  // Only web addresses open from here; the chip shows any other.
  if (!link) return;
  // Without a text of its own a cell can show that of its neighbour, and under a drawing that of
  // the drawing, which may name another site.
  if (link.reasons.length || link.blank || covered) warning.value = link;
  else await openLink(link.url);
}
async function openLink(url: string) {
  warning.value = null;
  said.value = "";
  try {
    await shell.openLink(url);
  } catch (e) {
    said.value = e instanceof Error ? e.message : String(e);
  }
}
async function copyLink() {
  const url = warning.value?.url ?? "";
  warning.value = null;
  await navigator.clipboard.writeText(url).catch(() => (said.value = "The link could not be copied."));
}
const dialogOpen = computed(() => noApp.value || !!warning.value);
watch(dialogOpen, (is) => !is && view.value?.focus());

// ---- keys --------------------------------------------------------------------

/**
 * Tab goes on from the cells or the page to the foot, Shift+Tab back to the commands. The package
 * would move to the next cell, or keep the focus in the document, and nobody could leave with the keyboard.
 */
function leave(e: KeyboardEvent) {
  if (!document.activeElement?.closest(".sheet, .pages")) return;
  const stops = [...document.querySelectorAll<HTMLElement>("#office > :not(main) :is(button, input):not(:disabled, [tabindex='-1'])")];
  const foot = document.querySelector(".foot");
  const to = e.shiftKey ? stops.filter((s) => !foot?.contains(s)).at(-1) : stops.find((s) => foot?.contains(s));
  if (!to) return;
  e.preventDefault();
  e.stopPropagation();
  to.focus();
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Tab") {
    keyed.value = true;
    if (!e.metaKey && !e.ctrlKey && !dialogOpen.value) leave(e);
  }
  if (dialogOpen.value || e.isComposing) return;
  const mod = MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
  const key = e.key.toLowerCase();
  const now = shown.value;
  const act = (what: () => unknown) => {
    e.preventDefault();
    e.stopPropagation();
    void what();
  };
  if (e.ctrlKey && !e.metaKey && !e.altKey && (e.key === "PageUp" || e.key === "PageDown")) {
    if (now?.sheets.length) act(() => now.showSheet(Math.min(now.sheets.length - 1, Math.max(0, now.sheet + (e.key === "PageDown" ? 1 : -1)))));
    return;
  }
  if (e.key === "Escape" && finding.value) return act(closeFind);
  if (!mod || e.altKey) return;
  if (key === "f" && !e.shiftKey) act(openFind);
  else if (key === "s" && !e.shiftKey) act(() => save(false));
  // The menu bar has it on macOS.
  else if (key === "w" && !MAC) act(() => shell.close());
  else if (now && (key === "+" || key === "=")) act(() => now.zoomTo(nextZoom(now.percent, 1, now.most)));
  else if (now && (key === "-" || key === "_")) act(() => now.zoomTo(nextZoom(now.percent, -1)));
  else if (now && key === "0") act(() => now.zoomReset());
}

/** The focus was last moved with Tab, not by a press or by the window. */
const keyed = ref(false);
const onPress = () => (keyed.value = false);
const onPointer = (e: PointerEvent) => (pointer = { x: e.clientX, y: e.clientY });
onMounted(async () => {
  window.addEventListener("resize", onResize);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("pointerdown", onPress, true);
  window.addEventListener("pointermove", onPointer, { passive: true, capture: true });
  // Read and shown before the file is: the title bar is never empty for long.
  void shell.name().then((n) => (name.value ||= document.title = n));
  // The reader ended while the file was shown: what is on screen stays only until it is scrolled, so the window says so.
  watchReader((why) => fail(why));
  await start();
});
onBeforeUnmount(() => {
  window.removeEventListener("resize", onResize);
  window.removeEventListener("keydown", onKey, true);
  window.removeEventListener("pointerdown", onPress, true);
  window.removeEventListener("pointermove", onPointer, true);
});
const findTip = MAC ? "Find (⌘F)" : "Find (Ctrl+F)";
const saveTip = MAC ? "Save… (⌘S)" : "Save… (Ctrl+S)";
</script>

<template>
  <header class="titlebar" data-tauri-drag-region><h1 data-tauri-drag-region>{{ name }}</h1></header>
  <div class="commands" role="toolbar" aria-label="File">
    <button type="button" class="quiet nm" :title="narrow ? 'Open in default app' : undefined" :aria-label="narrow ? 'Open in default app' : undefined" @click="save(true)"><Glyph name="external" /><span v-if="!narrow">Open in default app</span></button>
    <button type="button" class="quiet nm" :title="saveTip" :aria-label="narrow ? 'Save…' : undefined" @click="save(false)"><Glyph name="import" /><span v-if="!narrow">Save…</span></button>
    <button v-if="shown" type="button" class="quiet nm find" :class="{ on: finding }" :title="findTip" :aria-label="narrow ? 'Find' : undefined" :aria-expanded="finding" @click="openFind"><Glyph name="search" /><span v-if="!narrow">Find</span></button>
  </div>
  <div class="lines">
    <p v-if="said" class="line warn" role="alert"><Glyph name="warning" :size="14" /><span>{{ said }}</span></p>
    <template v-if="file && !failed">
      <p v-if="file.macros" class="line" role="status"><Glyph name="shield" :size="14" /><span>{{ NOTICES.macros }}</span></p>
      <p v-if="simplified" class="line" role="status"><Glyph name="info" :size="14" /><span>{{ NOTICES.simplified }}</span></p>
      <p v-if="shown?.cut" class="line" role="status"><Glyph name="info" :size="14" /><span>{{ NOTICES.cut }}</span></p>
    </template>
    <FindBar v-if="finding && shown" ref="findBar" :find="shown.find" @search="shown?.search($event)" @next="shown?.nextHit($event)" @close="closeFind" />
  </div>
  <main id="office-content" ref="content" :class="{ keyed }">
    <div v-if="failed" class="state" role="alert">
      <Glyph :name="failed.icon" :size="28" />
      <h2>{{ failed.title }}</h2>
      <p>{{ failed.text }}</p>
      <button v-if="failed.retry" type="button" class="nm" @click="start">Try again</button>
    </div>
    <component :is="VIEWS[file.format]" v-else-if="file" ref="view" :key="attempt" :name="name" :narrow="narrow" @failed="fail" @simplified="simplified = true" @link="onLink" @hover="onHover" />
    <div v-if="loading" class="state" role="status"><span class="opening"><span class="spinner"></span>Opening the file…</span></div>
  </main>
  <Foot v-if="shown" :view="shown" :narrow="narrow" @zoom="shown?.zoomTo($event)" @reset="shown?.zoomReset()" @sheet="shown?.showSheet($event)" />
  <SveltePart v-if="hovered && content" :key="`${hovered.link}/${hovered.at.x}/${hovered.at.y}`" :part="LinkChip" :with="{ hovered: { href: hovered.link, rect: hovered.at }, anchor: content }" />
  <SveltePart v-if="warning" :key="warning.href" :part="LinkWarning" :with="{ link: warning, onopen: () => warning && openLink(warning.url), oncopy: copyLink, onclose: () => (warning = null) }" />
  <SveltePart v-if="noApp" :part="OfficeNoApp" :with="{ name, onsave: () => { noApp = false; void save(false); }, onclose: () => (noApp = false) }" />
</template>
