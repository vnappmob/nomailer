<script setup lang="ts">
/** A presentation: the current slide and the column of small ones, with the text of the slide for screen readers. */
import "amba-office-vue/dist/slides.css";
import { ContextMenu } from "amba-office-vue";
import { installDocumentFonts, provideSlidePort, SlideEditor, slideText, type DocumentMenuRequest, type SlideHost, type SlideTextKey } from "amba-office-vue/slides";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { failedParts } from "./failedParts";
import { limited, MOST_HITS } from "./findLimit";
import { onFontsLoaded, requestFonts } from "./fonts";
import { contentRead, isFailure, partText, read, readsOnly, type Failure } from "./host";
import { closing, dialog, history, LOCALE, NoZoom, ownText, setting } from "./parts";
import { listSlides } from "./slideList";
import { placeText, type FindState, type View } from "./view";
import { PAD, PX_PER_PT, useOpeningSize } from "./zoom";

const props = defineProps<{ name: string; narrow: boolean }>();
const emit = defineEmits<{ failed: [why: Failure] }>();
installDocumentFonts({ request: requestFonts, onLoaded: onFontsLoaded });

const root = useTemplateRef<HTMLElement>("root");
const editor = useTemplateRef<InstanceType<typeof SlideEditor>>("editor");
const menu = shallowRef<DocumentMenuRequest | null>(null);
const parts = failedParts((slide) => `.slide-canvas:not(.slide-canvas--thumb)[data-slide="${slide}"]`);

/** Why the layout failed; the package passes on only a text. */
let why: Failure | null = null;
const host = readsOnly<SlideHost>(
  {
    layout: (locale) =>
      (read("deckLayout", { locale }) as ReturnType<SlideHost["layout"]>).catch((e: unknown) => {
        if (isFailure(e)) why = e;
        throw e;
      }),
    slide: (slide, version, locale) =>
      parts.watch(slide, async () => {
        const drawing = await read<ArrayBuffer>("deckSlide", { slide, version, locale });
        contentRead();
        return drawing;
      }),
    layouts: () => read("deckLayouts"),
    chartData: (slide, shapeId) => read("deckChart", { slide, shapeId }),
    tableGrid: (slide, shapeId) => read("deckTable", { slide, shapeId }),
    textFormat: (slide, shapeId, para, from, to, cell = null) => read("deckFormat", { slide, shapeId, cell, para, from, to }),
  },
  [
    "editSlides", "revert", "editText", "createText", "formatText", "shiftLevels", "setNotes", "changeLayout", "transformShape", "reorderShape", "duplicateShape", "pasteShapes",
    "deleteShape", "insertPicture", "replaceImage", "insertTable", "editTable", "insertChart", "setChartData",
  ],
);

provideSlidePort<SlideTextKey>({
  file: { key: () => "file", has: () => true, name: () => props.name, version: () => "file" },
  host: () => host,
  errorText: partText,
  isStale: (e) => isFailure(e) && e.kind === "conflict",
  refusalText: () => null,
  t: (key, params) => ownText(key, params) ?? slideText(key, params),
  locale: () => LOCALE,
  useBusy: () => ({ busy: ref(false) }),
  closing,
  setting,
  useHighlightDismiss: () => {},
  dialog,
  PicturePicker: null,
  ZoomCluster: NoZoom as never,
  barEnd: shallowRef(null),
  drop: null,
  extras: () => ({ marks: ref([]), flashedSlides: ref([]), menuItems: () => [], history }),
});

const layout = computed(() => editor.value?.layout ?? null);
const count = computed(() => layout.value?.slideCount ?? 0);
const current = computed(() => editor.value?.current ?? 0);
const cut = computed(() => !!layout.value?.truncated);
const place = computed(() => placeText("Slide", current.value, count.value, cut.value));

watch(
  [() => props.narrow, editor],
  () => {
    if (editor.value) editor.value.thumbsOpen = !props.narrow;
  },
  { immediate: true, flush: "post" },
);

const zoom = useOpeningSize({
  body: () => root.value?.querySelector<HTMLElement>("[data-testid='slides-body']") ?? null,
  // 100 % is the whole slide in view.
  opening(width, height) {
    const l = layout.value;
    if (!l || !width || !height) return null;
    const room = Math.min((width - 2 * PAD) / l.width, (height - 2 * PAD) / l.height) / PX_PER_PT;
    return Math.max(1, room * 100);
  },
  now: () => (editor.value ? (editor.value.scale / PX_PER_PT) * 100 : 100),
  set: (percent) => editor.value && (editor.value.zoom = percent),
  relative: true,
});

/** The text of the slide shown, by paragraph. */
const reading = computed(() => {
  const out = new Map<string, string>();
  for (const line of layout.value?.texts ?? []) {
    if (line.slide !== current.value) continue;
    const key = `${line.shape}/${line.paragraph}`;
    out.set(key, `${out.get(key) ?? ""}${line.text}`);
  }
  return [...out].filter(([, text]) => text.trim());
});

// The column of small slides is a list box, which the package does not say yet.
let observer: MutationObserver | null = null;
onMounted(() => {
  const list = () => root.value && listSlides(root.value, count.value);
  observer = new MutationObserver(list);
  observer.observe(root.value!, { childList: true, subtree: true, attributeFilter: ["aria-current"] });
  list();
});
onBeforeUnmount(() => observer?.disconnect());
// The focus stays on the current slide of the column when a key moves on from there.
watch(current, async () => {
  if (!document.activeElement?.closest("[data-testid='slides-thumbs']")) return;
  await nextTick();
  root.value?.querySelector<HTMLElement>(`[data-testid='slides-thumbs'] [data-slide="${current.value}"]`)?.focus();
});

const more = ref(false);
/** Looks for the matches now, up to the limit; the package takes them from here. */
const look = () => (more.value = limited(MOST_HITS, () => editor.value?.hits.length).more);
watch(layout, look, { flush: "sync" });
const find = computed<FindState>(() => ({ query: editor.value?.query ?? "", hits: editor.value?.hits.length ?? 0, index: editor.value?.hitIndex ?? -1, more: more.value, busy: false }));
function nextHit(dir: 1 | -1) {
  const e = editor.value;
  if (!e?.hits.length) return;
  e.hitIndex = (e.hitIndex + dir + e.hits.length) % e.hits.length;
  e.go(e.hits[e.hitIndex].slide);
}

defineExpose({
  percent: computed(() => zoom.percent()),
  zoomTo: (percent) => zoom.to(percent),
  zoomReset: () => zoom.reset(),
  find,
  most: 400,
  openFind() {
    if (editor.value) editor.value.findOpen = true;
    look();
  },
  search(query) {
    if (editor.value) editor.value.query = query;
    look();
  },
  nextHit,
  closeFind() {
    if (editor.value) editor.value.findOpen = false;
  },
  focus: () => root.value?.querySelector<HTMLElement>("[data-testid='slide-deck-viewer']")?.focus({ preventScroll: true }),
  place,
  cut,
  note: "Layout may differ from PowerPoint.",
  sheets: [],
  sheet: 0,
  showSheet: () => {},
  stats: [],
} satisfies { [K in keyof View]: unknown } & Pick<View, "zoomTo" | "search">);
</script>

<template>
  <div ref="root" class="slides">
    <SlideEditor ref="editor" class="fills" read-only role="document" :aria-label="place ? `${name}, ${place}` : name" @fallback="emit('failed', why ?? { kind: 'failed', code: 'corrupt', message: $event })" @request-context-menu="menu = $event" />
    <div class="sr-only" data-reading :aria-label="place" role="group">
      <p v-for="[key, text] in reading" :key="`${current}/${key}`">{{ text }}</p>
    </div>
    <component :is="'style'">{{ parts.css.value }}</component>
    <ContextMenu v-if="menu?.items?.length" :at="menu" :items="menu.items" label="Text" @close="menu = null" />
  </div>
</template>
