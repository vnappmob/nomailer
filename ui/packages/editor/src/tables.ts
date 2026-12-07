/**
 * Tables of the composer (card ux-97, D96): what a table carries (column
 * widths, alignment, borders, padding, cell shading, vertical alignment), the
 * commands of the Table menu and of Table properties, and dragging a column
 * border. Everything is written as attributes and inline styles that the
 * core's allow-list keeps (`sanitize_composed`, invariant 7) and that mail
 * clients draw.
 */

import { Extension, type Editor, type JSONContent } from "@tiptap/core";
import { Table, TableCell, TableHeader, TableRow } from "@tiptap/extension-table";
import type { Node as PMNode } from "@tiptap/pm/model";
import { closeHistory } from "@tiptap/pm/history";
import { Plugin, PluginKey, type EditorState, type Transaction } from "@tiptap/pm/state";
import { CellSelection, TableMap, cellAround, mergeCells, selectedRect, toggleHeader } from "@tiptap/pm/tables";
import type { EditorView } from "@tiptap/pm/view";
import {
  CELL_PADDING,
  borderValue,
  distributeWidths,
  fitColumn,
  joinedParagraphs,
  resizeBoundary,
  resizeLabel,
  scaleWidths,
  splitCellIn,
  type CellPadding,
  type TableBorders,
} from "./tableGrid.ts";

const COLOUR = /^#[0-9a-f]{6}$/i;
const colour = (v: unknown) => (typeof v === "string" && COLOUR.test(v.trim()) ? v.trim().toLowerCase() : null);
const hexOf = (css: string) => {
  const m = /rgb\(\s*(\d+),\s*(\d+),\s*(\d+)\s*\)/.exec(css);
  if (m) return `#${[m[1], m[2], m[3]].map((n) => Number(n).toString(16).padStart(2, "0")).join("")}`;
  return colour(css);
};
/** The colour of a CSS border such as `1px solid #a5a5a5`, or null. */
const borderColourOf = (css: string) => {
  const m = /(#[0-9a-f]{6}|rgb\([^)]*\))/i.exec(css);
  return m ? hexOf(m[1]!) : null;
};
const pixels = (v: string | null | undefined) => {
  const m = /^\s*(\d+)(?:px)?\s*$/.exec(v ?? "");
  return m ? Number(m[1]) : null;
};

/** The widths of a table's columns from its first row, or null when one is unknown. */
export function columnWidths(table: PMNode): number[] | null {
  const map = TableMap.get(table);
  const widths: Array<number | null> = Array.from({ length: map.width }, () => null);
  for (let i = 0; i < map.map.length; i++) {
    const col = i % map.width;
    if (widths[col] !== null) continue;
    const cell = table.nodeAt(map.map[i]!);
    const rect = map.findCell(map.map[i]!);
    const cw = cell?.attrs["colwidth"] as number[] | null | undefined;
    if (cw && cw.length === rect.right - rect.left) widths[col] = cw[col - rect.left] ?? null;
  }
  return widths.every((w) => w !== null) ? (widths as number[]) : null;
}

/**
 * The table: alignment (`align` and auto margins), borders (the `border`
 * attribute, a border style for a colour or the outside border), padding as
 * `cellpadding`, and a width when every column has one.
 */
export const NmTable = Table.extend({
  addAttributes() {
    const none = () => ({});
    return {
      align: {
        default: null,
        parseHTML: (el: HTMLElement) => (el.getAttribute("align") === "center" || (el.style.marginLeft === "auto" && el.style.marginRight === "auto") ? "center" : null),
        renderHTML: none,
      },
      borders: {
        default: "all",
        parseHTML: (el: HTMLElement): TableBorders => {
          if (el.getAttribute("border") === "0") return el.style.borderStyle === "solid" || /solid/.test(el.style.border) ? "outside" : "none";
          return "all";
        },
        renderHTML: none,
      },
      borderColour: {
        default: null,
        parseHTML: (el: HTMLElement) => borderColourOf(el.style.border || el.getAttribute("style") || ""),
        renderHTML: none,
      },
      padding: {
        default: "normal",
        parseHTML: (el: HTMLElement): CellPadding => {
          const p = Number(el.getAttribute("cellpadding"));
          return p <= CELL_PADDING.compact ? (el.hasAttribute("cellpadding") ? "compact" : "normal") : p >= CELL_PADDING.wide ? "wide" : "normal";
        },
        renderHTML: none,
      },
    };
  },
  renderHTML({ node }) {
    const { attrs, cols } = tableDom(node);
    return ["table", attrs, ["colgroup", {}, ...cols.map((style) => ["col", style ? { style } : {}])], ["tbody", 0]];
  },
  addNodeView() {
    return ({ node }) => new NmTableView(node);
  },
});

/** The table element's attributes and the style of each `col`, from the node. */
function tableDom(node: PMNode): { attrs: Record<string, string>; cols: Array<string | null> } {
  const a = node.attrs as { align: string | null; borders: TableBorders; borderColour: string | null; padding: CellPadding };
  const widths = columnWidths(node);
  const style = ["border-collapse: collapse"];
  if (widths) style.push(`width: ${widths.reduce((x, y) => x + y, 0)}px`);
  if (a.borders === "outside" || (a.borders === "all" && a.borderColour)) style.push(`border: ${borderValue(a.borderColour)}`);
  if (a.align === "center") style.push("margin-left: auto", "margin-right: auto");
  const attrs: Record<string, string> = {
    border: a.borders === "all" ? "1" : "0",
    cellpadding: String(CELL_PADDING[a.padding] ?? CELL_PADDING.normal),
    style: style.join("; "),
  };
  if (a.align === "center") attrs["align"] = "center";
  const width = TableMap.get(node).width;
  return { attrs, cols: Array.from({ length: width }, (_, i) => (widths ? `width: ${widths[i]}px` : null)) };
}

/**
 * The table in the editor: the same element as the saved HTML, redrawn when
 * its cells' widths change, which a plain rendering would not do because the
 * table node itself is unchanged.
 */
class NmTableView {
  dom: HTMLTableElement;
  contentDOM: HTMLTableSectionElement;
  private colgroup: HTMLTableColElement;

  constructor(private node: PMNode) {
    this.dom = document.createElement("table");
    this.colgroup = document.createElement("colgroup");
    this.contentDOM = document.createElement("tbody");
    this.dom.append(this.colgroup, this.contentDOM);
    this.draw();
  }

  private draw() {
    const { attrs, cols } = tableDom(this.node);
    for (const name of ["border", "cellpadding", "style", "align"]) {
      if (attrs[name] === undefined) this.dom.removeAttribute(name);
      else if (this.dom.getAttribute(name) !== attrs[name]) this.dom.setAttribute(name, attrs[name]!);
    }
    const have = [...this.colgroup.children];
    if (have.length !== cols.length || cols.some((c, i) => (have[i]!.getAttribute("style") ?? null) !== c)) {
      this.colgroup.replaceChildren(
        ...cols.map((style) => {
          const col = document.createElement("col");
          if (style) col.setAttribute("style", style);
          return col;
        }),
      );
    }
  }

  update(node: PMNode): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    this.draw();
    return true;
  }

  ignoreMutation(m: { type: string; target: Node }): boolean {
    return (m.type === "attributes" && m.target === this.dom) || this.colgroup === m.target || this.colgroup.contains(m.target);
  }
}

/** What a cell carries besides its spans: its widths, shading, vertical alignment and border. */
function cellAttributes() {
  return {
    colwidth: {
      default: null,
      parseHTML: (el: HTMLElement) => {
        const own = el.getAttribute("data-colwidth") ?? el.getAttribute("colwidth");
        if (own) {
          const list = own.split(",").map((w) => parseInt(w, 10));
          return list.every((w) => w > 0) ? list : null;
        }
        const span = Number(el.getAttribute("colspan") ?? "1");
        const w = pixels(el.style.width);
        return span === 1 && w ? [w] : null;
      },
      renderHTML: (a: Record<string, unknown>) => {
        const cw = a["colwidth"];
        if (!Array.isArray(cw) || cw.length === 0 || !cw.every((w) => typeof w === "number" && w > 0)) return {};
        return { "data-colwidth": cw.join(","), style: `width: ${cw.reduce((x: number, y: number) => x + y, 0)}px` };
      },
    },
    background: {
      default: null,
      parseHTML: (el: HTMLElement) => hexOf(el.style.backgroundColor),
      renderHTML: (a: Record<string, unknown>) => (a["background"] ? { style: `background-color: ${String(a["background"])}` } : {}),
    },
    verticalAlign: {
      default: null,
      parseHTML: (el: HTMLElement) => {
        const v = el.style.verticalAlign;
        return v === "middle" || v === "bottom" || v === "top" ? v : null;
      },
      renderHTML: (a: Record<string, unknown>) => (a["verticalAlign"] ? { style: `vertical-align: ${String(a["verticalAlign"])}` } : {}),
    },
    border: {
      default: null,
      parseHTML: (el: HTMLElement) => {
        const c = borderColourOf(el.style.border);
        return c ? borderValue(c) : null;
      },
      renderHTML: (a: Record<string, unknown>) => (a["border"] ? { style: `border: ${String(a["border"])}` } : {}),
    },
  };
}

export const NmTableCell = TableCell.extend({
  addAttributes() {
    return { ...this.parent?.(), ...cellAttributes() };
  },
});

export const NmTableHeader = TableHeader.extend({
  addAttributes() {
    return { ...this.parent?.(), ...cellAttributes() };
  },
});

export { TableRow as NmTableRow };

// ---- commands ---------------------------------------------------------------------

/** The table around the selection: its node, its position and its map. */
export function currentTable(state: EditorState): { node: PMNode; pos: number; map: TableMap } | null {
  const $cell = cellAround(state.selection.$anchor) ?? (state.selection instanceof CellSelection ? state.selection.$anchorCell : null);
  if (!$cell) return null;
  for (let d = $cell.depth; d > 0; d--) {
    const node = $cell.node(d);
    if (node.type.spec["tableRole"] === "table") return { node, pos: $cell.before(d), map: TableMap.get(node) };
  }
  return null;
}

/** The widths of the table's columns as they are drawn, from the cells on screen. */
export function measuredWidths(view: EditorView, table: { node: PMNode; pos: number; map: TableMap }): number[] {
  const known = columnWidths(table.node);
  if (known) return known;
  const { map } = table;
  const edges: Array<number | null> = Array.from({ length: map.width + 1 }, () => null);
  const start = table.pos + 1;
  for (let i = 0; i < map.map.length; i++) {
    const rel = map.map[i]!;
    const rect = map.findCell(rel);
    const dom = view.nodeDOM(start + rel);
    if (!(dom instanceof HTMLElement)) continue;
    const box = dom.getBoundingClientRect();
    edges[rect.left] ??= box.left;
    edges[rect.right] ??= box.right;
  }
  const widths: number[] = [];
  for (let c = 0; c < map.width; c++) {
    const a = edges[c];
    const b = edges[c + 1];
    widths.push(a != null && b != null ? Math.max(1, Math.round(b - a)) : 80);
  }
  return widths;
}

/** Writes one width per column on every cell of the table, or clears them (`null`). */
export function setColumnWidths(tr: Transaction, table: { node: PMNode; pos: number; map: TableMap }, widths: number[] | null): Transaction {
  const { map, node } = table;
  const seen = new Set<number>();
  for (let i = 0; i < map.map.length; i++) {
    const rel = map.map[i]!;
    if (seen.has(rel)) continue;
    seen.add(rel);
    const cell = node.nodeAt(rel);
    if (!cell) continue;
    const rect = map.findCell(rel);
    const colwidth = widths ? widths.slice(rect.left, rect.right) : null;
    tr.setNodeMarkup(table.pos + 1 + rel, undefined, { ...cell.attrs, colwidth });
  }
  return tr;
}

/** Sets attributes of every cell of the table. */
function setEveryCell(tr: Transaction, table: { node: PMNode; pos: number; map: TableMap }, attrs: Record<string, unknown>) {
  const seen = new Set<number>();
  for (const rel of table.map.map) {
    if (seen.has(rel)) continue;
    seen.add(rel);
    const cell = table.node.nodeAt(rel);
    if (cell) tr.setNodeMarkup(table.pos + 1 + rel, undefined, { ...cell.attrs, ...attrs });
  }
}

/** The width the editor's text may take, for a table's largest width. */
export function contentWidth(view: EditorView): number {
  const el = view.dom as HTMLElement;
  const cs = getComputedStyle(el);
  return Math.max(100, Math.floor(el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight)));
}

export interface TableSettings {
  /** null: Automatic. */
  width: number | null;
  align: "left" | "center";
  borders: TableBorders;
  borderColour: string | null;
  padding: CellPadding;
  /** The current column's width in pixels. */
  columnWidth: number;
  verticalAlign: "top" | "middle" | "bottom";
  headerRow: boolean;
}

/** The settings Table properties opens with, read from the table at the cursor. */
export function tableSettings(editor: Editor): TableSettings | null {
  const t = currentTable(editor.state);
  if (!t) return null;
  const widths = measuredWidths(editor.view, t);
  const fixed = columnWidths(t.node);
  const rect = selectedRect(editor.state);
  const cell = t.node.nodeAt(t.map.map[rect.top * t.map.width + rect.left]!);
  const first = t.node.firstChild;
  let headerRow = first !== null && first.childCount > 0;
  first?.forEach((c) => {
    if (c.type.spec["tableRole"] !== "header_cell") headerRow = false;
  });
  return {
    width: fixed ? fixed.reduce((a, b) => a + b, 0) : null,
    align: t.node.attrs["align"] === "center" ? "center" : "left",
    borders: (t.node.attrs["borders"] as TableBorders) ?? "all",
    borderColour: (t.node.attrs["borderColour"] as string | null) ?? null,
    padding: (t.node.attrs["padding"] as CellPadding) ?? "normal",
    columnWidth: widths[rect.left] ?? 80,
    verticalAlign: (cell?.attrs["verticalAlign"] as TableSettings["verticalAlign"] | null) ?? "top",
    headerRow,
  };
}

/** Applies Table properties as one step of Undo. */
export function applyTableSettings(editor: Editor, s: TableSettings): boolean {
  const { state, view } = editor;
  const t = currentTable(state);
  if (!t) return false;
  const rect = selectedRect(state);
  const tr = state.tr;
  tr.setNodeMarkup(t.pos, undefined, { ...t.node.attrs, align: s.align === "center" ? "center" : null, borders: s.borders, borderColour: s.borderColour, padding: s.padding });
  let widths: number[] | null = null;
  if (s.width !== null) {
    const now = measuredWidths(view, t);
    const col = Math.max(1, Math.round(s.columnWidth));
    const others = now.filter((_, i) => i !== rect.left);
    const rest = Math.max(others.length * 24, s.width - col);
    const scaled = others.length > 0 ? scaleWidths(others, rest) : [];
    widths = [];
    for (let i = 0, k = 0; i < now.length; i++) widths.push(i === rect.left ? col : scaled[k++]!);
  }
  setColumnWidths(tr, { ...t, node: tr.doc.nodeAt(t.pos)! }, widths);
  const table = { ...t, node: tr.doc.nodeAt(t.pos)! };
  setEveryCell(tr, table, { border: cellBorder(s.borders, s.borderColour) });
  const after = { ...table, node: tr.doc.nodeAt(t.pos)! };
  for (let row = rect.top; row < rect.bottom; row++) {
    for (let col = rect.left; col < rect.right; col++) {
      const rel = after.map.map[row * after.map.width + col]!;
      const cell = tr.doc.nodeAt(t.pos + 1 + rel);
      if (cell) tr.setNodeMarkup(t.pos + 1 + rel, undefined, { ...cell.attrs, verticalAlign: s.verticalAlign === "top" ? null : s.verticalAlign });
    }
  }
  // The header row in the same step of Undo: the toggle runs on the state after the other changes.
  const before = tableSettings(editor);
  if (before && before.headerRow !== s.headerRow) {
    toggleHeader("row")(state.apply(tr), (more) => more.steps.forEach((step) => tr.step(step)));
  }
  view.dispatch(closeHistory(tr));
  editor.commands.focus();
  return true;
}

/**
 * A cell's own border: only for all borders in a chosen colour. Without one,
 * the table's `border` attribute draws the grid (`1`) or leaves it out (`0`).
 */
function cellBorder(borders: TableBorders, c: string | null): string | null {
  return borders === "all" && c ? borderValue(c) : null;
}

/** Table ▾ › Borders: all, outside or none, in the table's colour. */
export function setTableBorders(editor: Editor, borders: TableBorders): boolean {
  const t = currentTable(editor.state);
  if (!t) return false;
  const tr = editor.state.tr.setNodeMarkup(t.pos, undefined, { ...t.node.attrs, borders });
  const c = t.node.attrs["borderColour"] as string | null;
  setEveryCell(tr, { ...t, node: tr.doc.nodeAt(t.pos)! }, { border: cellBorder(borders, c) });
  editor.view.dispatch(closeHistory(tr));
  editor.commands.focus();
  return true;
}

/** Cell shading of the selected cells, or of the cell at the cursor; null removes it. */
export function setCellShading(editor: Editor, value: string | null): boolean {
  return editor.chain().focus().setCellAttribute("background", value === null ? null : colour(value)).run();
}

/** Merge cells, with the text of the merged cells joined by spaces into one paragraph. */
export function mergeSelectedCells(editor: Editor): boolean {
  const { state, view } = editor;
  if (!(state.selection instanceof CellSelection)) return false;
  let merged: Transaction | null = null;
  if (!mergeCells(state, (tr) => (merged = tr))) return false;
  const tr = merged as unknown as Transaction;
  const $cell = cellAround(tr.selection.$anchor) ?? (tr.selection instanceof CellSelection ? tr.selection.$anchorCell : null);
  const cellPos = $cell ? $cell.pos : null;
  const cell = cellPos !== null ? tr.doc.nodeAt(cellPos) : null;
  if (cell && cellPos !== null) {
    const json = cell.toJSON() as JSONContent;
    const content = joinedParagraphs(json.content ?? []);
    const node = state.schema.nodeFromJSON({ ...json, content });
    tr.replaceWith(cellPos, cellPos + cell.nodeSize, node);
  }
  view.dispatch(closeHistory(tr.scrollIntoView()));
  editor.commands.focus();
  return true;
}

/** Merge cells is possible: more than one cell selected, in a rectangle. */
export function canMerge(editor: Editor): boolean {
  return editor.state.selection instanceof CellSelection && mergeCells(editor.state);
}

/** Split cell… with a number of columns and rows; the text stays in the first cell. */
export function splitCurrentCell(editor: Editor, cols: number, rows: number): boolean {
  const { state, view } = editor;
  const t = currentTable(state);
  if (!t) return false;
  const rect = selectedRect(state);
  const json = t.node.toJSON() as JSONContent;
  const next = splitCellIn(json, rect.top, rect.left, cols, rows);
  if (!next) return false;
  const node = state.schema.nodeFromJSON(next);
  const tr = state.tr.replaceWith(t.pos, t.pos + t.node.nodeSize, node);
  view.dispatch(closeHistory(tr.scrollIntoView()));
  editor.commands.focus();
  return true;
}

/** The columns and rows a cell is split into by default: its own spans, or two columns. */
export function splitDefaults(editor: Editor): { cols: number; rows: number } {
  const t = currentTable(editor.state);
  if (!t) return { cols: 2, rows: 1 };
  const rect = selectedRect(editor.state);
  const rel = t.map.map[rect.top * t.map.width + rect.left]!;
  const cell = t.node.nodeAt(rel);
  const cs = Number(cell?.attrs["colspan"] ?? 1);
  const rs = Number(cell?.attrs["rowspan"] ?? 1);
  return cs > 1 || rs > 1 ? { cols: cs, rows: rs } : { cols: 2, rows: 1 };
}

/** Distribute columns evenly: the selected columns, or all of them; the table keeps its width. */
export function distributeColumns(editor: Editor): boolean {
  const { state, view } = editor;
  const t = currentTable(state);
  if (!t) return false;
  const widths = measuredWidths(view, t);
  const rect = selectedRect(state);
  const ranged = state.selection instanceof CellSelection && rect.right - rect.left > 1;
  const next = ranged ? distributeWidths(widths, rect.left, rect.right - 1) : distributeWidths(widths);
  view.dispatch(closeHistory(setColumnWidths(state.tr, t, next)));
  editor.commands.focus();
  return true;
}

// ---- dragging a column border (screen `cmpx-table-resize`) -------------------------

const resizeKey = new PluginKey("nmTableResize");

/** How near a cell's right edge the pointer must be to grab the border, in pixels. */
const GRAB = 5;

interface Hover {
  tablePos: number;
  boundary: number;
}

/** The overlay of the border being hovered or dragged: a guide, a handle and a label. Outside the editor's DOM. */
class Overlay {
  guide = document.createElement("div");
  handle = document.createElement("div");
  badge = document.createElement("div");

  constructor() {
    const g = this.guide.style;
    Object.assign(g, { position: "fixed", width: "0", borderLeft: "2px dashed var(--accent, #0f6cbd)", zIndex: "25", pointerEvents: "none", display: "none" });
    const h = this.handle.style;
    Object.assign(h, {
      position: "fixed",
      width: "14px",
      height: "22px",
      marginLeft: "-7px",
      marginTop: "-11px",
      borderRadius: "4px",
      background: "var(--surface-raised, #fff)",
      border: "1.5px solid var(--accent, #0f6cbd)",
      boxShadow: "var(--shadow-1, none)",
      cursor: "col-resize",
      zIndex: "26",
      display: "none",
      boxSizing: "border-box",
    });
    this.handle.setAttribute("aria-hidden", "true");
    this.handle.className = "nm-col-handle";
    this.handle.title = "Drag to resize the column. Double-click to fit the text.";
    const b = this.badge.style;
    Object.assign(b, {
      position: "fixed",
      padding: "3px 7px",
      borderRadius: "var(--radius-sm, 4px)",
      background: "var(--text, #1d2125)",
      color: "var(--canvas, #fff)",
      font: "600 11px var(--font-ui, system-ui)",
      whiteSpace: "nowrap",
      boxShadow: "var(--shadow-2, none)",
      zIndex: "27",
      pointerEvents: "none",
      display: "none",
    });
    this.badge.setAttribute("role", "status");
    document.body.append(this.guide, this.handle, this.badge);
  }

  show(x: number, top: number, bottom: number) {
    Object.assign(this.guide.style, { display: "block", left: `${x - 1}px`, top: `${top - 8}px`, height: `${bottom - top + 12}px` });
    Object.assign(this.handle.style, { display: "block", left: `${x}px`, top: `${(top + bottom) / 2}px` });
  }

  label(text: string | null, x: number, top: number) {
    if (text === null) {
      this.badge.style.display = "none";
      return;
    }
    this.badge.textContent = text;
    Object.assign(this.badge.style, { display: "block", top: `${top - 30}px` });
    const w = this.badge.offsetWidth;
    this.badge.style.left = `${Math.max(4, Math.min(window.innerWidth - w - 4, x - w / 2))}px`;
  }

  hide() {
    this.guide.style.display = "none";
    this.handle.style.display = "none";
    this.badge.style.display = "none";
  }

  destroy() {
    this.guide.remove();
    this.handle.remove();
    this.badge.remove();
  }
}

/** The x of each column boundary of a table on screen, and its top and bottom. */
function tableEdges(view: EditorView, tablePos: number): { edges: number[]; top: number; bottom: number; el: HTMLElement } | null {
  const node = view.state.doc.nodeAt(tablePos);
  const el = view.nodeDOM(tablePos);
  if (!node || !(el instanceof HTMLElement)) return null;
  const table = el.tagName === "TABLE" ? el : el.querySelector("table");
  if (!table) return null;
  const t = { node, pos: tablePos, map: TableMap.get(node) };
  const widths = measuredWidths(view, t);
  const box = table.getBoundingClientRect();
  const edges = [box.left];
  for (const w of widths) edges.push(edges[edges.length - 1]! + w);
  // Measured from the cells, so the last edge is the table's right side.
  const right = box.right;
  const scale = (right - box.left) / Math.max(1, edges[edges.length - 1]! - box.left);
  return { edges: edges.map((x) => box.left + (x - box.left) * scale), top: box.top, bottom: box.bottom, el: table };
}

/** The names of the table's columns for the drag label: the text of the first row's cells. */
function columnNames(node: PMNode): string[] {
  const map = TableMap.get(node);
  return Array.from({ length: map.width }, (_, c) => {
    const text = node.nodeAt(map.map[c]!)?.textContent.trim() ?? "";
    return text.length > 18 ? `${text.slice(0, 17)}…` : text;
  });
}

/** The width a column's text needs on one line, measured off screen with the cells' font. */
function naturalWidth(view: EditorView, tablePos: number, col: number): number {
  const node = view.state.doc.nodeAt(tablePos);
  if (!node) return 0;
  const map = TableMap.get(node);
  const probe = document.createElement("div");
  Object.assign(probe.style, { position: "fixed", left: "-10000px", top: "0", visibility: "hidden", whiteSpace: "nowrap" });
  document.body.append(probe);
  let widest = 0;
  for (let row = 0; row < map.height; row++) {
    const rel = map.map[row * map.width + col]!;
    const rect = map.findCell(rel);
    if (rect.left !== col || rect.right !== col + 1) continue;
    const dom = view.nodeDOM(tablePos + 1 + rel);
    if (!(dom instanceof HTMLElement)) continue;
    const cs = getComputedStyle(dom);
    probe.style.font = cs.font;
    probe.textContent = dom.textContent ?? "";
    widest = Math.max(widest, probe.offsetWidth + parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight) + 2);
  }
  probe.remove();
  return widest;
}

/**
 * Dragging a column border (card ux-97): the pointer near a border shows a
 * guide and a handle; dragging the handle moves the border with a label of
 * the two widths, keeping the table's width; a double click fits the column
 * to its text. One drag is one step of Undo. The keyboard sets widths in
 * Table properties instead.
 */
export const TableResize = Extension.create({
  name: "nmTableResize",
  addProseMirrorPlugins() {
    let overlay: Overlay | null = null;
    let hover: Hover | null = null;
    let drag: { tablePos: number; boundary: number; startX: number; start: number[]; current: number[]; original: PMNode } | null = null;

    const place = (view: EditorView, h: Hover) => {
      const e = tableEdges(view, h.tablePos);
      if (!e || !overlay) return;
      overlay.show(e.edges[h.boundary]!, e.top, e.bottom);
    };

    const write = (view: EditorView, tablePos: number, widths: number[], history: boolean, own = false) => {
      const node = view.state.doc.nodeAt(tablePos);
      if (!node) return;
      const tr = setColumnWidths(view.state.tr, { node, pos: tablePos, map: TableMap.get(node) }, widths);
      if (!history) tr.setMeta("addToHistory", false);
      else if (own) closeHistory(tr);
      view.dispatch(tr);
    };

    const startDrag = (view: EditorView, event: MouseEvent) => {
      if (!hover) return;
      const node = view.state.doc.nodeAt(hover.tablePos);
      if (!node) return;
      event.preventDefault();
      const start = measuredWidths(view, { node, pos: hover.tablePos, map: TableMap.get(node) });
      drag = { tablePos: hover.tablePos, boundary: hover.boundary, startX: event.clientX, start, current: start, original: node };
      const names = columnNames(node);
      const max = contentWidth(view);
      document.body.style.cursor = "col-resize";
      const move = (e: MouseEvent) => {
        if (!drag) return;
        drag.current = resizeBoundary(drag.start, drag.boundary, e.clientX - drag.startX, max);
        write(view, drag.tablePos, drag.current, false);
        const edges = tableEdges(view, drag.tablePos);
        if (edges && overlay) {
          overlay.show(edges.edges[drag.boundary]!, edges.top, edges.bottom);
          overlay.label(resizeLabel(names, drag.current, drag.boundary), edges.edges[drag.boundary]!, edges.top);
        }
      };
      const up = () => {
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", up);
        document.body.style.cursor = "";
        if (!drag) return;
        const { tablePos, start, current, original } = drag;
        drag = null;
        overlay?.label(null, 0, 0);
        // The drag's steps stay out of the history: the table goes back to
        // what it was, then the whole drag is one step of Undo.
        const now = view.state.doc.nodeAt(tablePos);
        if (now) {
          const back = view.state.tr.replaceWith(tablePos, tablePos + now.nodeSize, original).setMeta("addToHistory", false);
          view.dispatch(back);
        }
        if (current.some((w, i) => w !== start[i])) write(view, tablePos, current, true, true);
        view.focus();
      };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
    };

    const fit = (view: EditorView) => {
      if (!hover) return;
      const node = view.state.doc.nodeAt(hover.tablePos);
      if (!node) return;
      const widths = measuredWidths(view, { node, pos: hover.tablePos, map: TableMap.get(node) });
      const next = fitColumn(widths, hover.boundary - 1, naturalWidth(view, hover.tablePos, hover.boundary - 1), contentWidth(view));
      write(view, hover.tablePos, next, true, true);
      place(view, hover);
    };

    return [
      new Plugin({
        key: resizeKey,
        view(view) {
          overlay = new Overlay();
          const onDown = (e: MouseEvent) => startDrag(view, e);
          const onDouble = (e: MouseEvent) => {
            e.preventDefault();
            fit(view);
          };
          const onLeave = (e: MouseEvent) => {
            if (!drag && !(e.relatedTarget instanceof Node && view.dom.contains(e.relatedTarget))) {
              hover = null;
              overlay?.hide();
            }
          };
          overlay.handle.addEventListener("mousedown", onDown);
          overlay.handle.addEventListener("dblclick", onDouble);
          overlay.handle.addEventListener("mouseleave", onLeave);
          const away = () => {
            if (!drag) {
              hover = null;
              overlay?.hide();
            }
          };
          window.addEventListener("scroll", away, true);
          return {
            update() {
              if (hover && !drag) place(view, hover);
            },
            destroy() {
              window.removeEventListener("scroll", away, true);
              overlay?.destroy();
              overlay = null;
            },
          };
        },
        props: {
          handleDOMEvents: {
            mousemove(view, event) {
              if (drag || !overlay || !view.editable) return false;
              const target = event.target instanceof Element ? event.target.closest("td, th") : null;
              let found: Hover | null = null;
              if (target && view.dom.contains(target)) {
                const pos = view.posAtDOM(target, 0);
                const $pos = view.state.doc.resolve(pos);
                for (let d = $pos.depth; d > 0; d--) {
                  if ($pos.node(d).type.spec["tableRole"] === "table") {
                    const tablePos = $pos.before(d);
                    const e = tableEdges(view, tablePos);
                    if (e) {
                      const i = e.edges.findIndex((x, k) => k > 0 && Math.abs(x - event.clientX) <= GRAB);
                      if (i > 0) found = { tablePos, boundary: i };
                    }
                    break;
                  }
                }
              }
              if (found) {
                hover = found;
                place(view, found);
              } else if (hover && !(event.relatedTarget === overlay.handle)) {
                hover = null;
                overlay.hide();
              }
              return false;
            },
            mouseleave(view, event) {
              if (!drag && event.relatedTarget !== overlay?.handle) {
                hover = null;
                overlay?.hide();
              }
              void view;
              return false;
            },
          },
        },
      }),
    ];
  },
});

export { CellSelection };
