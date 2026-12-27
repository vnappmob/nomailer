<script setup lang="ts">
/** A workbook: the grid of the package, with our tabs, sums and links around it. */
import { gridCellText, LIGHT_PALETTE, statText, type SheetTab } from "amba-office-render";
import { ContextMenu } from "amba-office-vue";
import {
  installDocumentFonts, SheetEditor, sheetText, useSheetFrozenView, useSheetLinks, useSheetShell, useSheetStats,
  type SheetEditTransport, type SheetLayoutData, type SheetMenuRequest, type SheetTextKey,
} from "amba-office-vue/sheet";
import { computed, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { placeInFile, type CellLink } from "./cellLinks";
import { covered } from "./covered";
import { onFontsLoaded, preloadFonts, requestFonts } from "./fonts";
import { contentRead, isFailure, partText, read, readsOnly, shell as host, type Failure } from "./host";
import { LOCALE, MAC, ownText, sameItems } from "./parts";
import { clampZoom, type FindState, type Stat, type View } from "./view";

const props = defineProps<{ name: string }>();
const emit = defineEmits<{ failed: [why: Failure]; link: [url: string, text: string, covered: boolean]; hover: [url: string | null, text: string] }>();
installDocumentFonts({ request: requestFonts, onLoaded: onFontsLoaded });

// The package takes no colours from its host: the headers of the selection in our accent, the current match orange as in messages.
Object.assign(LIGHT_PALETTE, {
  headerActiveBg: "#cfe5e1",
  headerActiveText: "#0b4f4a",
  findCurrentFill: "rgba(245, 158, 11, 0.35)",
  findCurrentLine: "#d97706",
});

const sheets = ref<SheetTab[]>([]);
/** Of every sheet, also those without a tab. */
let names: string[] = [];
/** The sheets that are shown up to a point only. */
const cutSheets = shallowRef<string[]>([]);
const menu = shallowRef<SheetMenuRequest | null>(null);
const fail = (e: unknown) => emit("failed", isFailure(e) ? e : { kind: "failed", code: "internal", message: String(e) });

/** The grid shows a failed read as text. */
const readable = <T>(answer: Promise<T>): Promise<T> =>
  answer.catch(() => {
    throw new Error(partText());
  });

interface Chart {
  kind?: string;
  list: unknown;
}

const edit = readsOnly<SheetEditTransport>(
  {
    readSpills: (sheet: string) => read("spills", { sheet }),
    readSelectionStats: (sheet, areas, locale) => read("stats", { sheet, areas, locale }),
  },
  // The optional calls are left out, which takes their controls away; these the editor requires.
  ["writeCells", "revertOwnerEdit", "paste", "fill", "previewFill", "putCells", "sheetTabs", "changeSheets", "previewSheetDelete"],
);

/** The sheet whose drawings were answered last; none while an answer is awaited, and what lies over a cell is then not known. */
let drawingsOf: string | null | undefined;
let drawingsAsked = 0;

const shownSheet = shallowRef<() => string | undefined>(() => undefined);
const frozen = useSheetFrozenView(() => shownSheet.value());
const shell = useSheetShell<SheetTab>({
  host: {
    grid: {
      fileKey: () => "file",
      source: () =>
        sheets.value.length
          ? {
              layout: (sheet) => readable(read<SheetLayoutData>("layout", { sheet })),
              async tile(sheet, area, locale, version) {
                const cells = await readable(read<ArrayBuffer>("tile", { sheet, area, locale, version }));
                contentRead();
                return cells;
              },
              async drawings(sheet, locale) {
                const mine = ++drawingsAsked;
                drawingsOf = undefined;
                const { charts } = await readable(read<{ charts: Chart[] }>("charts", { sheet, locale })).finally(() => {
                  if (mine === drawingsAsked) drawingsOf = sheet;
                });
                return { drawings: charts.map(({ list, ...c }) => ({ ...c, kind: c.kind ?? "chart", ambd: list })) } as never;
              },
            }
          : null,
      onSheetComplete: (cb) =>
        host.onSheetComplete(async ({ sheetIndex, fileVersion, error }) => {
          const sheet = names[sheetIndex];
          const whole = error || !sheet ? null : await read<SheetLayoutData>("layout", { sheet }).catch(() => null);
          // The head stays, which is then all there is to see of this sheet.
          if (!whole && sheet) cutSheets.value = [...cutSheets.value, sheet];
          cb({ sheetIndex, fileVersion, layout: whole, error });
        }),
      fonts: { preload: preloadFonts, onLoaded: onFontsLoaded, request: requestFonts },
    },
    zoom: { key: () => "file", load: () => null, save: () => {} },
    file: {
      key: () => "file",
      has: () => true,
      editableFormat: () => false,
      sheetsEditable: () => false,
      sheetless: () => false,
      binaryExt: () => null,
      name: () => props.name,
    },
    edit,
    search: {
      find: (sheet, query, locale, page) => read("find", { sheet, query, locale, page }),
      cancel: (searchId, release) => read("findCancel", { searchId, release }),
    },
    ownCopy: { remember: () => {}, isSameFile: () => false },
    region: (sheet, row, col) => read("region", { sheet, row, col }),
    activeSheet: { load: () => null, save: () => {} },
    text: (key: SheetTextKey, params) => ownText(key, params) ?? sheetText(key, params),
    refusalText: () => null,
    locale: () => LOCALE,
    mac: MAC,
    // The paper is white in both themes, and so are its headers.
    dark: () => false,
    placeKey: (place) => JSON.stringify(place),
    lockShownElsewhere: () => true,
    groupMenu: sameItems,
    fileVersion: () => (sheets.value.length ? "file" : undefined),
    busy: () => false,
    locked: () => true,
    readOnlyFormat: () => false,
    placeChanged: () => {},
    openMenu: (request) => void (request.items?.length && (menu.value = request)),
    cellEdited: () => {},
    openFailed: (why) => fail({ kind: "failed", code: "corrupt", message: why }),
    saveCopy: () => {},
  },
  sheets: () => sheets.value,
  emptySheet: (name) => ({ name, state: "visible", tabColor: null, chart: false }) as SheetTab,
  showFormulas: () => undefined,
  frozenView: () => frozen.frozenView(),
});
const { grid, sel, zoom } = shell;
shownSheet.value = () => shell.currentSheet.value?.name;

// ---- links -------------------------------------------------------------------

const links = shallowRef<{ sheet: string; list: CellLink[] } | null>(null);
watch(
  () => (grid.layout.value ? shell.currentSheet.value?.name : undefined),
  async (sheet) => {
    if (!sheet || links.value?.sheet === sheet) return;
    links.value = null;
    const list = await read<CellLink[]>("links", { sheet }).catch(() => []);
    if (shell.currentSheet.value?.name === sheet) links.value = { sheet, list };
  },
);
const linkAt = (row: number, col: number): CellLink | null =>
  links.value?.list.find((l) => row >= l.row && row <= l.lastRow && col >= l.col && col <= l.lastCol) ?? null;
const cellText = (row: number, col: number) => {
  const cell = grid.cellAt(row, col);
  return cell ? gridCellText(cell) : "";
};

const jumps = useSheetLinks({
  scroller: shell.scroller,
  tabs: () => sheets.value,
  activeSheetIndex: shell.activeSheetIndex,
  ready: () => laidOut(),
  select: (row, col) => sel.select(row, col, false, false),
  reveal: (row, col) => grid.scrollTo(row, col),
  openUrl: (url) => emit("link", url, "", true),
  pointAt: shell.pointAt,
  linkAt: () => null,
  linkedAt: () => null,
  pick: () => false,
  enabled: () => false,
  text: (key, params) => ownText(key, params) ?? sheetText(key, params),
  warn: (text) => (missing.value = text),
});
/** Said when a link names a sheet that is not there. */
const missing = ref("");
let forget = 0;
watch(missing, (text) => {
  clearTimeout(forget);
  if (text) forget = window.setTimeout(() => (missing.value = ""), 4000);
});

/** Resolves once the sheet just chosen is laid out. */
function laidOut(): Promise<void> {
  return new Promise((done) => {
    const stop = watch(
      () => !grid.loading.value && !!grid.layout.value,
      (ready) => {
        if (!ready) return;
        queueMicrotask(() => stop());
        done();
      },
      { immediate: true },
    );
  });
}

/** Where the press began: a drag over cells that ends on a link is a selection, not a click. */
let pressed: { row: number; col: number } | null = null;
function follow(row: number, col: number) {
  const link = linkAt(row, col);
  if (!link) return;
  if (link.url) {
    const geo = grid.geometry.value;
    return emit("link", link.url, cellText(row, col), !geo || drawingsOf !== (shownSheet.value() ?? null) || covered(geo, grid.charts.value, row, col));
  }
  const to = link.location ? placeInFile(link.location) : null;
  if (to) void jumps.jumpTo(to.sheet, to.row, to.col);
}

shell.attach({
  hover(cell) {
    const link = cell && linkAt(cell.row, cell.col);
    if (shell.scroller.value) shell.scroller.value.style.cursor = link ? "pointer" : "";
    emit("hover", link?.url ?? null, cell ? cellText(cell.row, cell.col) : "");
  },
  click(e, cell) {
    const from = pressed;
    pressed = null;
    if (e.button !== 0 || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) return;
    if (cell && from?.row === cell.row && from.col === cell.col && !sel.isRange.value) follow(cell.row, cell.col);
  },
});
const onDown = (e: PointerEvent) => (pressed = shell.cellUnder(e));
/**
 * The grid keeps the focus in a hidden text field, so that typing opens a cell. Nothing is typed
 * here. While a field takes text, macOS asks the page for its selection, and holds the view until
 * the page answers: one that never does would outlive its window (docs/02-architecture.md,
 * "Limits after reading").
 */
const root = useTemplateRef<HTMLElement>("root");
onMounted(() => {
  for (const field of root.value?.querySelectorAll("textarea") ?? []) field.readOnly = true;
});

/** Return opens the link of the selected cell, as the click does. */
function onKey(e: KeyboardEvent) {
  if (e.key !== "Enter" || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) return;
  const { row, col } = sel.active.value;
  if (!linkAt(row, col)) return;
  e.preventDefault();
  e.stopPropagation();
  follow(row, col);
}

// What a screen reader hears for the selected cell: "B5, 45,500".
const spoken = {
  ...shell,
  coordinate: computed(() => {
    void grid.dataVersion.value;
    const { row, col } = sel.active.value;
    const text = cellText(row, col);
    const link = linkAt(row, col);
    return [shell.coordinate.value, text || "empty", ...(link ? ["link"] : [])].join(", ");
  }),
} as typeof shell;

onMounted(async () => {
  try {
    const list = await read<{ sheets: SheetTab[]; activeTab: number }>("tabs");
    names = list.sheets.map((s) => s.name);
    // Hidden sheets have no tab, and a sheet that is only a chart cannot be drawn yet.
    const usable = list.sheets.filter((s) => s.state === "visible" && !s.chart);
    if (!usable.length) return fail({ kind: "failed", code: "unsupported", message: "no sheet to show" });
    const active = usable.findIndex((s) => s.name === list.sheets[list.activeTab]?.name);
    sheets.value = usable;
    shell.activeSheetIndex.value = Math.max(0, active);
    if (active > 0) await laidOut();
    shell.focusGrid();
  } catch (e) {
    fail(e);
  }
});

const { stats } = useSheetStats({
  edit,
  file: { has: () => true },
  geometry: grid.geometry,
  ranges: () => sel.usedRanges.value,
  cell: { loaded: grid.isLoaded, at: grid.cellAt },
  sheetName: () => shell.currentSheet.value?.name,
  locale: () => LOCALE,
  fileVersion: () => grid.layout.value?.fileVersion,
  exact: () => true,
});

// ---- what the frame shows ----------------------------------------------------

const { find } = shell;
// The first match is shown at once, as in a document and a presentation; the package waits for Return.
watch(
  () => find.shown.value && find.index.value < 0 && find.matches.value.length > 0,
  (waits) => waits && find.next(),
);
const findNow = computed<FindState>(() => ({
  query: find.query.value,
  hits: find.matches.value.length,
  index: find.index.value,
  more: find.truncated.value,
  busy: false,
}));
const sums = computed<Stat[]>(() => {
  const s = stats.value;
  if (!s || s.numericCount < 2) return [];
  return (["average", "count", "sum"] as const).flatMap((k) => {
    const text = statText(s, k, LOCALE);
    return text === null ? [] : [{ label: { average: "Average", count: "Count", sum: "Sum" }[k], text }];
  });
});
/** The zoom the sheet was saved with, as Excel opens it. */
const opened = computed(() => (grid.layout.value as { zoom?: number } | null)?.zoom || 100);

defineExpose({
  percent: computed(() => zoom.pct.value),
  most: 400,
  zoomTo: (percent) => zoom.set(clampZoom(percent)),
  zoomReset: () => zoom.set(clampZoom(opened.value)),
  find: findNow,
  openFind: () => find.open(),
  search: (query) => (find.query.value = query),
  nextHit: (dir) => void (dir > 0 ? find.next() : find.prev()),
  closeFind: () => find.close(),
  focus: () => shell.focusGrid(),
  place: "",
  cut: computed(() => cutSheets.value.includes(shell.currentSheet.value?.name ?? "")),
  note: "",
  sheets: computed(() => sheets.value.map((s) => s.name)),
  sheet: computed(() => shell.activeSheetIndex.value),
  showSheet: (index) => (shell.activeSheetIndex.value = index),
  stats: sums,
} satisfies { [K in keyof View]: unknown } & Pick<View, "zoomTo" | "nextHit" | "search" | "showSheet">);
</script>

<template>
  <div ref="root" class="sheet" @pointerdown.capture="onDown" @keydown.capture="onKey">
    <SheetEditor :shell="spoken" />
    <ContextMenu v-if="menu?.items" :at="menu" :items="menu.items" label="Cell" @close="menu = null" />
    <p v-if="missing" class="toast" role="status">{{ missing }}</p>
  </div>
</template>
