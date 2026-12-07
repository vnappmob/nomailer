/**
 * Pure helpers for tables (card ux-97, D96): the grid of a table's cells,
 * splitting a cell, and column widths. They work on the editor's JSON and on
 * plain numbers, so the Node test runner can check them without a DOM.
 */

import type { JSONContent } from "@tiptap/core";

/** The narrowest a column may become by dragging or fitting, in pixels. */
export const MIN_COLUMN_PX = 24;

/** The most rows or columns Split cell makes. */
export const MAX_SPLIT = 10;

/** Cell padding of Table properties, written as the table's `cellpadding`. */
export const CELL_PADDING = { compact: 2, normal: 6, wide: 10 } as const;
export type CellPadding = keyof typeof CELL_PADDING;

/** Borders of Table properties and Table ▾ › Borders. */
export type TableBorders = "all" | "outside" | "none";

/** The border colour when none was chosen: the grey of the Theme colours. */
export const DEFAULT_BORDER_COLOUR = "#a5a5a5";

/**
 * Theme colours for Cell shading and the border colour (screen
 * `cmpx-table-shading`): three rows of ten, as Outlook's palette is laid out.
 * Names are for screen readers.
 */
export const SHADING_COLOURS: ReadonlyArray<{ name: string; value: string }> = [
  { name: "White", value: "#ffffff" },
  { name: "Black", value: "#000000" },
  { name: "Light grey", value: "#e7e6e6" },
  { name: "Blue grey", value: "#44546a" },
  { name: "Blue", value: "#4472c4" },
  { name: "Orange", value: "#ed7d31" },
  { name: "Grey", value: "#a5a5a5" },
  { name: "Gold", value: "#ffc000" },
  { name: "Light blue", value: "#5b9bd5" },
  { name: "Green", value: "#70ad47" },
  { name: "White, darker 5%", value: "#f2f2f2" },
  { name: "Black, lighter 50%", value: "#7f7f7f" },
  { name: "Light grey, darker 10%", value: "#d0cece" },
  { name: "Blue grey, lighter 80%", value: "#d6dce4" },
  { name: "Blue, lighter 80%", value: "#d9e2f3" },
  { name: "Orange, lighter 80%", value: "#fbe5d5" },
  { name: "Grey, lighter 80%", value: "#ededed" },
  { name: "Gold, lighter 80%", value: "#fff2cc" },
  { name: "Light blue, lighter 80%", value: "#deebf7" },
  { name: "Green, lighter 80%", value: "#e2efd9" },
  { name: "White, darker 15%", value: "#d8d8d8" },
  { name: "Black, lighter 35%", value: "#595959" },
  { name: "Light grey, darker 25%", value: "#aeabab" },
  { name: "Blue grey, lighter 60%", value: "#adb9ca" },
  { name: "Blue, lighter 60%", value: "#b4c6e7" },
  { name: "Orange, lighter 60%", value: "#f7cbac" },
  { name: "Grey, lighter 60%", value: "#dbdbdb" },
  { name: "Gold, lighter 60%", value: "#fee599" },
  { name: "Light blue, lighter 60%", value: "#bdd7ee" },
  { name: "Green, lighter 60%", value: "#c5e0b3" },
];

/** A cell placed on the table's grid. */
export interface PlacedCell {
  row: number;
  col: number;
  rowspan: number;
  colspan: number;
  cell: JSONContent;
}

/** A table as a grid: its cells with their places, and the width of each column when known. */
export interface Grid {
  width: number;
  height: number;
  cells: PlacedCell[];
  widths: Array<number | null>;
}

const span = (v: unknown) => (typeof v === "number" && Number.isInteger(v) && v >= 1 ? v : 1);

/** Places every cell of a table on its grid, following rowspans and colspans. */
export function gridOf(table: JSONContent): Grid {
  const taken: boolean[][] = [];
  const cells: PlacedCell[] = [];
  const rows = table.content ?? [];
  let width = 0;
  rows.forEach((row, r) => {
    taken[r] ??= [];
    let c = 0;
    for (const cell of row.content ?? []) {
      while (taken[r]![c]) c += 1;
      const rowspan = span(cell.attrs?.["rowspan"]);
      const colspan = span(cell.attrs?.["colspan"]);
      for (let dr = 0; dr < rowspan; dr++) {
        taken[r + dr] ??= [];
        for (let dc = 0; dc < colspan; dc++) taken[r + dr]![c + dc] = true;
      }
      cells.push({ row: r, col: c, rowspan, colspan, cell });
      c += colspan;
      width = Math.max(width, c);
    }
  });
  const widths: Array<number | null> = Array.from({ length: width }, () => null);
  for (const p of cells) {
    const cw = p.cell.attrs?.["colwidth"];
    if (!Array.isArray(cw) || cw.length !== p.colspan) continue;
    cw.forEach((w, k) => {
      if (widths[p.col + k] === null && typeof w === "number" && w > 0) widths[p.col + k] = w;
    });
  }
  return { width, height: Math.max(rows.length, taken.length), cells, widths };
}

/** The table again from its grid; cells keep their attributes, with spans and widths from the grid. */
export function tableOf(grid: Grid, table: JSONContent): JSONContent {
  const known = grid.widths.every((w) => w !== null);
  const rows: JSONContent[] = [];
  for (let r = 0; r < grid.height; r++) {
    const content = grid.cells
      .filter((p) => p.row === r)
      .sort((a, b) => a.col - b.col)
      .map((p) => ({
        ...p.cell,
        attrs: {
          ...p.cell.attrs,
          colspan: p.colspan,
          rowspan: p.rowspan,
          colwidth: known ? (grid.widths.slice(p.col, p.col + p.colspan) as number[]) : null,
        },
      }));
    if (content.length > 0) rows.push({ type: "tableRow", content });
  }
  return { ...table, content: rows };
}

/** Splits `total` into `parts` whole numbers that add up to it, the remainder on the last. */
function shares(total: number, parts: number): number[] {
  const each = Math.floor(total / parts);
  return Array.from({ length: parts }, (_, i) => (i === parts - 1 ? total - each * (parts - 1) : each));
}

/**
 * Split cell (screen `cmpx-table-split`): the cell whose top left corner is at
 * `row`, `col` becomes `cols` by `rows` cells, 1 to {@link MAX_SPLIT} each.
 * A merged cell is divided along its own columns and rows where it has enough
 * of them; otherwise new grid columns or rows are added after its last one,
 * and the cells beside it span them, as Word does. The text stays in the
 * first new cell; the others are empty and keep the cell's shading and
 * borders. Returns null when there is no cell there.
 */
export function splitCellIn(table: JSONContent, row: number, col: number, cols: number, rows: number): JSONContent | null {
  const n = Math.max(1, Math.min(MAX_SPLIT, Math.round(cols)));
  const m = Math.max(1, Math.min(MAX_SPLIT, Math.round(rows)));
  const grid = gridOf(table);
  const target = grid.cells.find((p) => p.row === row && p.col === col);
  if (!target) return null;
  if (n > target.colspan) {
    const add = n - target.colspan;
    const last = target.col + target.colspan - 1;
    for (const p of grid.cells) {
      if (p === target) continue;
      if (p.col > last) p.col += add;
      else if (p.col + p.colspan - 1 >= last) p.colspan += add;
    }
    const w = grid.widths[last] ?? null;
    grid.widths.splice(last, 1, ...(w === null ? Array.from({ length: add + 1 }, () => null) : shares(w, add + 1)));
    target.colspan += add;
    grid.width += add;
  }
  if (m > target.rowspan) {
    const add = m - target.rowspan;
    const last = target.row + target.rowspan - 1;
    for (const p of grid.cells) {
      if (p === target) continue;
      if (p.row > last) p.row += add;
      else if (p.row + p.rowspan - 1 >= last) p.rowspan += add;
    }
    target.rowspan += add;
    grid.height += add;
  }
  const { colspan: C, rowspan: R } = target;
  const { colwidth: _cw, colspan: _cs, rowspan: _rs, ...keep } = target.cell.attrs ?? {};
  const parts: PlacedCell[] = [];
  for (let j = 0; j < m; j++) {
    const r0 = target.row + Math.floor((j * R) / m);
    const r1 = target.row + Math.floor(((j + 1) * R) / m);
    for (let i = 0; i < n; i++) {
      const c0 = target.col + Math.floor((i * C) / n);
      const c1 = target.col + Math.floor(((i + 1) * C) / n);
      const first = i === 0 && j === 0;
      parts.push({
        row: r0,
        col: c0,
        rowspan: r1 - r0,
        colspan: c1 - c0,
        cell: { type: target.cell.type, attrs: { ...keep }, content: first ? target.cell.content : [{ type: "paragraph" }] },
      });
    }
  }
  grid.cells.splice(grid.cells.indexOf(target), 1, ...parts);
  return tableOf(grid, table);
}

/**
 * Dragging the border on the right of column `boundary - 1` by `dx` pixels
 * (screen `cmpx-table-resize`). Between two columns the left one grows and
 * the right one shrinks, so the table keeps its width; the outer right border
 * changes the last column and so the table, up to `maxTotal`. No column gets
 * narrower than `min`.
 */
export function resizeBoundary(widths: readonly number[], boundary: number, dx: number, maxTotal = Infinity, min = MIN_COLUMN_PX): number[] {
  const out = [...widths];
  const w = out.length;
  if (boundary < 1 || boundary > w) return out;
  if (boundary < w) {
    const pair = out[boundary - 1]! + out[boundary]!;
    const left = Math.max(min, Math.min(pair - min, Math.round(out[boundary - 1]! + dx)));
    out[boundary - 1] = left;
    out[boundary] = pair - left;
    return out;
  }
  const others = out.slice(0, -1).reduce((a, b) => a + b, 0);
  out[w - 1] = Math.max(min, Math.min(Math.round(out[w - 1]! + dx), Math.floor(maxTotal - others)));
  return out;
}

/**
 * Double click on a border: column `col` fits its content (`natural` pixels);
 * the column on its right gives or takes the difference, so the table keeps
 * its width. The last column changes the table, up to `maxTotal`.
 */
export function fitColumn(widths: readonly number[], col: number, natural: number, maxTotal = Infinity, min = MIN_COLUMN_PX): number[] {
  const current = widths[col];
  if (current === undefined) return [...widths];
  return resizeBoundary(widths, col + 1, Math.ceil(natural) - current, maxTotal, min);
}

/** The same total spread evenly over columns `from` to `to` (inclusive); the others keep theirs. */
export function distributeWidths(widths: readonly number[], from = 0, to = widths.length - 1): number[] {
  const out = [...widths];
  const total = out.slice(from, to + 1).reduce((a, b) => a + b, 0);
  shares(total, to - from + 1).forEach((w, k) => (out[from + k] = w));
  return out;
}

/** Widths scaled to a new total, whole pixels that add up to it exactly. */
export function scaleWidths(widths: readonly number[], total: number, min = MIN_COLUMN_PX): number[] {
  const goal = Math.max(Math.round(total), min * widths.length);
  const sum = widths.reduce((a, b) => a + b, 0) || 1;
  const out = widths.map((w) => Math.max(min, Math.floor((w * goal) / sum)));
  const diff = goal - out.reduce((a, b) => a + b, 0);
  out[out.length - 1] = Math.max(min, out[out.length - 1]! + diff);
  return out;
}

/** The text of a cell's paragraphs joined by spaces, as Merge cells writes it. */
export function joinedParagraphs(blocks: JSONContent[]): JSONContent[] {
  const filled = blocks.filter((b) => b.type !== "paragraph" || (b.content?.length ?? 0) > 0);
  if (filled.length <= 1 || !filled.every((b) => b.type === "paragraph")) return filled.length > 0 ? filled : [{ type: "paragraph" }];
  const content: JSONContent[] = [];
  filled.forEach((p, i) => {
    if (i > 0) content.push({ type: "text", text: " " });
    content.push(...(p.content ?? []));
  });
  return [{ ...filled[0], content }];
}

/** The CSS border a cell or table gets for a border colour. */
export function borderValue(colour: string | null): string {
  return `1px solid ${colour ?? DEFAULT_BORDER_COLOUR}`;
}

/** The label of the drag badge: "Item 210 px · 2026 70 px", or one column at the outer border. */
export function resizeLabel(names: readonly string[], widths: readonly number[], boundary: number): string {
  const part = (i: number) => `${names[i] || `Column ${i + 1}`} ${widths[i]} px`;
  return boundary < widths.length ? `${part(boundary - 1)} · ${part(boundary)}` : part(boundary - 1);
}
