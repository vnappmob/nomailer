// Unit tests for press and drag to select in the message list and the look
// of a multiple selection (card ux-109). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  SCROLL_BAND,
  SCROLL_MAX,
  SCROLL_MIN,
  autoScrollSpeed,
  beginDragSelect,
  cancelDragSelect,
  classifyGesture,
  dragTo,
  finishDragSelect,
  rangeEndAt,
} from "../src/lib/dragSelect.ts";
import { extendSelection } from "../src/lib/listKeys.ts";
import { followsSelected, runEdge } from "../src/lib/selectionRuns.ts";

/** A header 28 px high, rows 1 to 3 of 56 px, a header, rows 4 and 5. */
const items = [
  { kind: "header", label: "Today", top: 0, height: 28 },
  { kind: "row", row: 1, index: 0, top: 28, height: 56 },
  { kind: "row", row: 2, index: 1, top: 84, height: 56 },
  { kind: "row", row: 3, index: 2, top: 140, height: 56 },
  { kind: "header", label: "Yesterday", top: 196, height: 28 },
  { kind: "row", row: 4, index: 3, top: 224, height: 56 },
  { kind: "row", row: 5, index: 4, top: 280, height: 56 },
];
const order = [1, 2, 3, 4, 5];

test("a press stays a click within 5 px, then the direction decides once", () => {
  assert.equal(classifyGesture(0, 0), "none");
  assert.equal(classifyGesture(3, 3), "none");
  assert.equal(classifyGesture(0, 4.9), "none");
  assert.equal(classifyGesture(0, 5), "select");
  assert.equal(classifyGesture(1, -6), "select");
  assert.equal(classifyGesture(-6, 1), "move");
  assert.equal(classifyGesture(6, 0), "move");
  // Exactly diagonal is a move, as the spec says (|dx| ≥ |dy|).
  assert.equal(classifyGesture(4, 4), "move");
  assert.equal(classifyGesture(4, -4.1), "select");
});

test("the range end: the row under the pointer, the anchor's side over a header, clamped outside", () => {
  assert.equal(rangeEndAt(items, 100, 0), 2);
  assert.equal(rangeEndAt(items, 225, 0), 4);
  // Over "Yesterday": dragging down from row 1 the range stops at row 3; dragging up from row 5 at row 4.
  assert.equal(rangeEndAt(items, 200, 0), 3);
  assert.equal(rangeEndAt(items, 200, 4), 4);
  // Over "Today" or above the list: the first row; below the list: the last row.
  assert.equal(rangeEndAt(items, 10, 4), 1);
  assert.equal(rangeEndAt(items, -500, 2), 1);
  assert.equal(rangeEndAt(items, 9999, 0), 5);
  assert.equal(rangeEndAt([], 10, 0), null);
});

test("a plain drag replaces the selection with the range, across headers, and shrinks back", () => {
  const s = beginDragSelect(order, { ids: [], anchor: 5 }, 5, 2, { toggle: false, shift: false });
  assert.equal(s.mode, "replace");
  assert.deepEqual(dragTo(s, 2), [2]);
  assert.deepEqual(dragTo(s, 4), [2, 3, 4]);
  assert.deepEqual(dragTo(s, 1), [1, 2]);
  const done = finishDragSelect(s, 4);
  assert.deepEqual(done, { selection: { ids: [2, 3, 4], anchor: 2, last: 4 }, open: null });
  // Back on the pressed row: one row, opened like a click.
  assert.deepEqual(finishDragSelect(s, 2), { selection: { ids: [], anchor: 2 }, open: 2 });
});

test("Cmd+drag from an unselected row adds the range", () => {
  const before = { ids: [1, 5], anchor: 5, last: 5 };
  const s = beginDragSelect(order, before, 5, 3, { toggle: true, shift: false });
  assert.equal(s.mode, "add");
  assert.deepEqual(dragTo(s, 4), [1, 3, 4, 5]);
  assert.deepEqual(finishDragSelect(s, 4).selection, { ids: [1, 3, 4, 5], anchor: 3, last: 4 });
});

test("Cmd+drag with only the open row selected adds to the open row", () => {
  const s = beginDragSelect(order, { ids: [], anchor: 1 }, 1, 3, { toggle: true, shift: false });
  assert.deepEqual(dragTo(s, 4), [1, 3, 4]);
});

test("Cmd+drag from a selected row takes the range out, as in the Finder", () => {
  const before = { ids: [1, 2, 3, 4, 5], anchor: 1 };
  const s = beginDragSelect(order, before, 1, 2, { toggle: true, shift: false });
  assert.equal(s.mode, "remove");
  assert.deepEqual(dragTo(s, 3), [1, 4, 5]);
  const done = finishDragSelect(s, 3);
  // The row under the release left the selection: the pane shows the row shown before.
  assert.deepEqual(done.selection.ids, [1, 4, 5]);
  assert.equal(done.selection.last, null);
  // Taking out all but one row opens that row.
  const all = beginDragSelect(order, { ids: [1, 2], anchor: 1 }, 1, 2, { toggle: true, shift: false });
  assert.deepEqual(finishDragSelect(all, 2), { selection: { ids: [], anchor: 1 }, open: 1 });
  // Taking out every row leaves nothing selected.
  assert.deepEqual(finishDragSelect(all, 1), { selection: { ids: [], anchor: null }, open: null });
});

test("Shift+drag runs from the existing anchor", () => {
  const s = beginDragSelect(order, { ids: [], anchor: 2 }, 2, 4, { toggle: false, shift: true });
  assert.equal(s.mode, "extend");
  assert.equal(s.anchor, 2);
  assert.deepEqual(dragTo(s, 4), [2, 3, 4]);
  assert.deepEqual(dragTo(s, 1), [1, 2]);
  // An anchor no longer listed: the range starts at the pressed row.
  const gone = beginDragSelect(order, { ids: [], anchor: 99 }, null, 4, { toggle: false, shift: true });
  assert.equal(gone.anchor, 4);
});

test("Escape gives back the selection from before the press", () => {
  const before = { ids: [1, 5], anchor: 5, last: 5 };
  const s = beginDragSelect(order, before, 5, 2, { toggle: false, shift: false });
  dragTo(s, 4);
  assert.deepEqual(cancelDragSelect(s), before);
});

test("auto-scroll: nothing outside the 40 px bands, 2 to 20 px per frame inside and beyond", () => {
  const top = 100;
  const bottom = 600;
  assert.equal(SCROLL_BAND, 40);
  assert.equal(autoScrollSpeed(350, top, bottom), 0);
  assert.equal(autoScrollSpeed(top + 40, top, bottom), -SCROLL_MIN);
  assert.equal(autoScrollSpeed(bottom - 40, top, bottom), SCROLL_MIN);
  assert.equal(autoScrollSpeed(top, top, bottom), -(SCROLL_MIN + SCROLL_MAX) / 2);
  assert.equal(autoScrollSpeed(top - 40, top, bottom), -SCROLL_MAX);
  assert.equal(autoScrollSpeed(bottom + 40, top, bottom), SCROLL_MAX);
  assert.equal(autoScrollSpeed(bottom + 400, top, bottom), SCROLL_MAX);
  // Deeper is faster.
  assert.ok(autoScrollSpeed(bottom - 10, top, bottom) > autoScrollSpeed(bottom - 30, top, bottom));
});

test("selected runs: rounded at their ends, split by a header, the row after a run loses its hairline", () => {
  const sel = new Set([2, 3, 4]);
  const is = (r) => sel.has(r);
  assert.equal(runEdge(items, 1, is), null);
  assert.deepEqual(runEdge(items, 2, is), { start: true, end: false });
  assert.deepEqual(runEdge(items, 3, is), { start: false, end: true });
  // Row 4 follows a header: a block of its own.
  assert.deepEqual(runEdge(items, 5, is), { start: true, end: true });
  assert.equal(runEdge(items, 0, is), null);
  assert.equal(followsSelected(items, 6, is), true);
  assert.equal(followsSelected(items, 5, is), false);
  assert.equal(followsSelected(items, 1, is), false);
});

test("Shift+Page Down, Page Up, Home and End extend by a page or to the ends", () => {
  const ids = [10, 11, 12, 13, 14, 15, 16];
  const page = extendSelection(ids, { ids: [], anchor: 11 }, 11, 1, 3);
  assert.deepEqual(page, { selection: { ids: [11, 12, 13, 14], anchor: 11, last: 14 }, lead: 14 });
  const end = extendSelection(ids, page.selection, 11, 1, Infinity);
  assert.deepEqual(end, { selection: { ids: [11, 12, 13, 14, 15, 16], anchor: 11, last: 16 }, lead: 16 });
  assert.equal(extendSelection(ids, end.selection, 11, 1, Infinity), null);
  const home = extendSelection(ids, end.selection, 11, -1, Infinity);
  assert.deepEqual(home, { selection: { ids: [10, 11], anchor: 11, last: 10 }, lead: 10 });
  const pageUp = extendSelection(ids, { ids: [], anchor: 15 }, 15, -1, 3);
  assert.deepEqual(pageUp, { selection: { ids: [12, 13, 14, 15], anchor: 15, last: 12 }, lead: 12 });
});
