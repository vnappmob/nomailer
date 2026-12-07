// Unit tests for the table helpers of card ux-97 (D96). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  distributeWidths,
  fitColumn,
  gridOf,
  joinedParagraphs,
  resizeBoundary,
  resizeLabel,
  scaleWidths,
  SHADING_COLOURS,
  splitCellIn,
} from "../src/tableGrid.ts";

const p = (text) => ({ type: "paragraph", content: [{ type: "text", text }] });
const cell = (text, attrs = {}) => ({ type: "tableCell", attrs: { colspan: 1, rowspan: 1, colwidth: null, ...attrs }, content: [p(text)] });
const row = (...cells) => ({ type: "tableRow", content: cells });
const table = (...rows) => ({ type: "table", attrs: { borders: "all" }, content: rows });
const texts = (t) => t.content.map((r) => r.content.map((c) => c.content.map((b) => (b.content ?? []).map((x) => x.text).join("")).join("/")));
const spans = (t) => t.content.map((r) => r.content.map((c) => `${c.attrs.colspan}x${c.attrs.rowspan}`));

test("the grid follows rowspans and colspans", () => {
  const t = table(row(cell("a", { rowspan: 2 }), cell("b")), row(cell("c")));
  const g = gridOf(t);
  assert.equal(g.width, 2);
  assert.equal(g.height, 2);
  assert.deepEqual(g.cells.map((c) => [c.row, c.col]), [[0, 0], [0, 1], [1, 1]]);
});

test("splitting a plain cell into two columns adds a grid column the others span", () => {
  const t = table(row(cell("a", { colwidth: [100] }), cell("b", { colwidth: [60] })), row(cell("c", { colwidth: [100] }), cell("d", { colwidth: [60] })));
  const out = splitCellIn(t, 0, 0, 2, 1);
  assert.deepEqual(texts(out), [["a", "", "b"], ["c", "d"]]);
  assert.deepEqual(spans(out), [["1x1", "1x1", "1x1"], ["2x1", "1x1"]]);
  // The split column's width is shared, so the table keeps its width.
  assert.deepEqual(out.content[0].content.map((c) => c.attrs.colwidth), [[50], [50], [60]]);
  assert.deepEqual(out.content[1].content[0].attrs.colwidth, [50, 50]);
});

test("the text stays in the first new cell and the others keep the shading", () => {
  const t = table(row(cell("x", { background: "#fff2cc" })));
  const out = splitCellIn(t, 0, 0, 2, 2);
  assert.deepEqual(texts(out), [["x", ""], ["", ""]]);
  for (const r of out.content) for (const c of r.content) assert.equal(c.attrs.background, "#fff2cc");
});

test("a merged cell splits back along its own columns", () => {
  const t = table(row(cell("ab", { colspan: 2 })), row(cell("c"), cell("d")));
  const out = splitCellIn(t, 0, 0, 2, 1);
  assert.deepEqual(spans(out), [["1x1", "1x1"], ["1x1", "1x1"]]);
  assert.deepEqual(texts(out), [["ab", ""], ["c", "d"]]);
});

test("splitting into rows adds grid rows that the neighbours span", () => {
  const t = table(row(cell("a"), cell("b")));
  const out = splitCellIn(t, 0, 1, 1, 3);
  assert.deepEqual(spans(out), [["1x3", "1x1"], ["1x1"], ["1x1"]]);
});

test("split counts stay between 1 and 10", () => {
  const out = splitCellIn(table(row(cell("a"))), 0, 0, 40, 0);
  assert.equal(out.content[0].content.length, 10);
  assert.equal(out.content.length, 1);
  assert.equal(splitCellIn(table(row(cell("a"))), 3, 3, 2, 1), null);
});

test("dragging an inner border keeps the table's width and a minimum of 24 px", () => {
  assert.deepEqual(resizeBoundary([170, 110, 110, 80], 1, 40), [210, 70, 110, 80]);
  assert.deepEqual(resizeBoundary([170, 110], 1, 500), [256, 24]);
  assert.deepEqual(resizeBoundary([170, 110], 1, -500), [24, 256]);
  const sum = (a) => a.reduce((x, y) => x + y, 0);
  assert.equal(sum(resizeBoundary([170, 110, 110, 80], 2, -33)), 470);
});

test("dragging the outer border changes the table, up to the editor's width", () => {
  assert.deepEqual(resizeBoundary([100, 100], 2, 50, 600), [100, 150]);
  assert.deepEqual(resizeBoundary([100, 100], 2, 900, 600), [100, 500]);
  assert.deepEqual(resizeBoundary([100, 100], 2, -900, 600), [100, 24]);
});

test("double click fits the column and the next one takes the difference", () => {
  assert.deepEqual(fitColumn([170, 110, 110], 0, 120.4), [121, 159, 110]);
  assert.deepEqual(fitColumn([100, 100], 1, 260, 300), [100, 200]);
});

test("distribute keeps the total", () => {
  assert.deepEqual(distributeWidths([200, 100, 70]), [123, 123, 124]);
  assert.deepEqual(distributeWidths([200, 100, 70, 30], 1, 2), [200, 85, 85, 30]);
  assert.deepEqual(scaleWidths([100, 300], 200), [50, 150]);
  assert.deepEqual(scaleWidths([1, 1, 1], 100).reduce((a, b) => a + b, 0), 100);
});

test("merged text is one paragraph joined by spaces", () => {
  assert.deepEqual(joinedParagraphs([p("2026"), { type: "paragraph" }, p("2027 quote")]), [
    { type: "paragraph", content: [{ type: "text", text: "2026" }, { type: "text", text: " " }, { type: "text", text: "2027 quote" }] },
  ]);
  assert.deepEqual(joinedParagraphs([{ type: "paragraph" }]), [{ type: "paragraph" }]);
});

test("the drag label names the two columns", () => {
  assert.equal(resizeLabel(["Item", "2026"], [210, 70], 1), "Item 210 px · 2026 70 px");
  assert.equal(resizeLabel(["", "2026"], [210, 70], 2), "2026 70 px");
  assert.equal(resizeLabel(["", ""], [210, 70], 1), "Column 1 210 px · Column 2 70 px");
});

test("the theme colours are three rows of ten distinct colours", () => {
  assert.equal(SHADING_COLOURS.length, 30);
  assert.equal(new Set(SHADING_COLOURS.map((c) => c.value)).size, 30);
  for (const c of SHADING_COLOURS) assert.match(c.value, /^#[0-9a-f]{6}$/);
});
