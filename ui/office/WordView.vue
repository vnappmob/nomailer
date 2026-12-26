<script setup lang="ts">
/** A document: the pages of the package, with their text beside them for screen readers. */
import "amba-office-vue/dist/word.css";
import { ContextMenu } from "amba-office-vue";
import { installWordFonts, provideWordPort, WordEditor, wordText, type WordHost, type WordMenuRequest, type WordTextKey } from "amba-office-vue/word";
import { computed, ref, shallowRef, useTemplateRef, watch } from "vue";
import { onFontsLoaded, requestFonts } from "./fonts";
import { contentRead, isFailure, partText, read, readsOnly, type Failure } from "./host";
import { closing, dialog, history, NoZoom, ownText, setting, viewItems } from "./parts";
import { failedParts } from "./failedParts";
import { placeText, type FindState, type View } from "./view";
import { PAD, PX_PER_PT, useOpeningSize } from "./zoom";

const props = defineProps<{ name: string }>();
const emit = defineEmits<{ failed: [why: Failure]; simplified: [] }>();
installWordFonts({ request: requestFonts, onLoaded: onFontsLoaded });

const root = useTemplateRef<HTMLElement>("root");
const editor = useTemplateRef<InstanceType<typeof WordEditor>>("editor");
const menu = shallowRef<WordMenuRequest | null>(null);
const parts = failedParts((page) => `.wpv-page[data-page="${page}"]`);

/** Why the first layout failed; the package passes on only a text. */
let why: Failure | null = null;
const laidOut = <T>(answer: Promise<T>): Promise<T> =>
  answer.catch((e: unknown) => {
    if (isFailure(e)) why = e;
    throw e;
  });

const host = readsOnly<WordHost>(
  {
    layout: (markup, lines) => laidOut(read("wordLayout", { markup, lines })),
    firstPages: (firstPages, markup, lines) => laidOut(read("wordLayout", { markup, lines, firstPages })),
    layoutUpdate: (base, basePartial, markup, lines) => read("wordUpdate", { base, basePartial, markup, lines }),
    page: (page, version, markup, lines) =>
      parts.watch(page, async () => {
        const drawing = await read<ArrayBuffer>("wordPage", { page, version, markup, lines });
        contentRead();
        return drawing;
      }),
    hit: (seen, at, markup) => read("wordHit", { seen, at, markup }),
    step: (seen, step, markup) => read("wordStep", { seen, step, markup }),
    runFormat: (range, target) => read("wordFormat", { range, target }),
    pageSetup: (section) => read("wordPageSetup", { section }),
  },
  [
    "typedLines", "checkParagraph", "checkRange", "editParagraph", "splitParagraph", "mergeParagraphs", "pasteParagraphs", "deleteBreak", "deleteRange", "replaceText", "revert",
    "restoreParagraphs", "format", "list", "reviewChanges", "addComment", "replyComment", "resolveComment", "deleteComment", "insertNote", "deleteNoteRefs", "insertImage", "resizeImage",
    "removeImage", "editTable", "insertTable", "pasteCells", "insertPageBreak", "setPageSetup", "createHeaderFooter", "setTitlePage", "insertPageField", "updateToc", "insertToc",
  ],
);

provideWordPort<WordTextKey>({
  file: { key: () => "file", has: () => true, name: () => props.name, version: () => "file" },
  host: () => host,
  errorText: partText,
  isStale: (e) => isFailure(e) && e.kind === "conflict",
  t: (key, params) => ownText(key, params) ?? wordText(key, params),
  useBusy: () => ({ busy: ref(false) }),
  closing,
  setting,
  groupMenu: viewItems,
  useHighlightDismiss: () => {},
  dialog,
  PicturePicker: null,
  ZoomCluster: NoZoom as never,
  barEnd: shallowRef(null),
  extras: () => ({ marksFor: () => [], menuItems: () => [], history }),
});

const layout = computed(() => editor.value?.layout ?? null);
const pages = computed(() => layout.value?.pageCount ?? 0);
const cut = computed(() => !!layout.value?.truncated);
const place = computed(() => placeText("Page", editor.value?.currentPage ?? 0, pages.value, cut.value));

const scroller = () => root.value?.querySelector<HTMLElement>("[data-testid='word-pages-body']") ?? null;
const zoom = useOpeningSize({
  body: scroller,
  // The width of the page when the window is narrower than it.
  opening(width) {
    const widest = Math.max(0, ...(layout.value?.pages.map((p) => p.width) ?? []));
    return widest && width ? Math.min(100, ((width - 2 * PAD) / (widest * PX_PER_PT)) * 100) : null;
  },
  now: () => (editor.value ? (editor.value.scale / PX_PER_PT) * 100 : 100),
  set: (percent) => editor.value && (editor.value.zoom = percent),
  relative: false,
});

// Tracked changes are shown as accepted, which the reader cannot tell before the layout.
watch(() => !!layout.value?.revisions?.length, (yes) => yes && emit("simplified"));

/** The text of the pages on screen, by paragraph. */
interface Read {
  key: string;
  level: number | null;
  text: string;
}
const reading = computed<Read[]>(() => {
  const l = layout.value;
  if (!l || !editor.value) return [];
  const [first, last] = editor.value.visibleRange;
  const levels = new Map(l.headings.map((h) => [h.paragraph, h.level]));
  return l.fragments
    .filter((f) => f.page >= first && f.page <= last && f.text.trim())
    .map((f) => ({ key: `${f.page}/${f.paragraph}/${f.start}`, level: levels.get(f.paragraph) ?? null, text: f.text }));
});

/** Before the first click there is no caret, and the package takes no key then: the keys scroll. */
function onKey(e: KeyboardEvent) {
  const body = scroller();
  if (!body || e.defaultPrevented || e.altKey || (e.target as HTMLElement).closest("input")) return;
  const mod = e.metaKey || e.ctrlKey;
  const end = body.scrollHeight;
  const page = body.clientHeight - 2 * PAD;
  const by = { ArrowUp: mod ? -end : -40, ArrowDown: mod ? end : 40, PageUp: -page, PageDown: page, " ": e.shiftKey ? -page : page, Home: -end, End: end }[e.key];
  if (by === undefined || (mod && !e.key.startsWith("Arrow") && e.key !== "Home" && e.key !== "End")) return;
  e.preventDefault();
  body.scrollTop += by;
}

const find = computed<FindState>(() => {
  const f = editor.value?.find;
  return { query: f?.query.value ?? "", hits: f?.hits.value.length ?? 0, index: f?.index.value ?? -1, more: false, busy: !!layout.value?.partial };
});

defineExpose({
  percent: computed(() => zoom.percent()),
  zoomTo: (percent) => zoom.to(percent),
  zoomReset: () => zoom.reset(),
  find,
  openFind: () => editor.value && (editor.value.find.open.value = true),
  search: (query) => editor.value && (editor.value.find.query.value = query),
  nextHit: (dir) => (dir > 0 ? editor.value?.find.next() : editor.value?.find.prev()),
  closeFind: () => editor.value?.find.close(),
  focus: () => root.value?.querySelector<HTMLElement>("[data-testid='word-pages-viewer']")?.focus({ preventScroll: true }),
  place,
  cut,
  note: "Page breaks may differ from Word.",
  sheets: [],
  sheet: 0,
  showSheet: () => {},
  stats: [],
} satisfies { [K in keyof View]: unknown } & Pick<View, "zoomTo" | "nextHit" | "search">);
</script>

<template>
  <div ref="root" class="pages" @keydown="onKey">
    <WordEditor ref="editor" class="fills" read-only role="document" :aria-label="place ? `${name}, ${place}` : name" @fallback="emit('failed', why ?? { kind: 'failed', code: 'corrupt', message: $event })" @request-context-menu="menu = $event" />
    <div class="sr-only" data-reading :aria-label="place" role="group">
      <template v-for="p in reading" :key="p.key">
        <component :is="p.level ? `h${Math.min(p.level + 1, 6)}` : 'p'">{{ p.text }}</component>
      </template>
    </div>
    <component :is="'style'">{{ parts.css.value }}</component>
    <ContextMenu v-if="menu?.items?.length" :at="menu" :items="menu.items" label="Text" @close="menu = null" />
  </div>
</template>
