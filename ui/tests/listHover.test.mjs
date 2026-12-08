// Unit tests for the hovered row of the message list (card ux-108): the row
// under the pointer is worked out from the layout and the scroll position,
// not from the engine's `:hover`. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hoveredRow, rowAt } from "../src/lib/listHover.ts";

/** A header 28 px high, then rows 1 to 3 of 56 px, a header, and rows 4 and 5. */
const items = [
  { kind: "header", label: "Today", top: 0, height: 28 },
  { kind: "row", row: { id: 1 }, index: 0, top: 28, height: 56 },
  { kind: "row", row: { id: 2 }, index: 1, top: 84, height: 56 },
  { kind: "row", row: { id: 3 }, index: 2, top: 140, height: 56 },
  { kind: "header", label: "Yesterday", top: 196, height: 28 },
  { kind: "row", row: { id: 4 }, index: 3, top: 224, height: 56 },
  { kind: "row", row: { id: 5 }, index: 4, top: 280, height: 56 },
];

/** The list at x 100 to 500 and y 50 to 250 of the window. */
const box = { left: 100, top: 50, right: 500, bottom: 250 };
const at = (x, y, more = {}) => hoveredRow({ pointer: { x, y }, over: true, box, scrollTop: 0, items, paused: false, ...more });

test("rowAt: the row whose box holds the offset; nothing over a header or past the end", () => {
  assert.equal(rowAt(items, 0), null);
  assert.equal(rowAt(items, 27.5), null);
  assert.deepEqual(rowAt(items, 28), { id: 1 });
  assert.deepEqual(rowAt(items, 83.9), { id: 1 });
  assert.deepEqual(rowAt(items, 84), { id: 2 });
  assert.equal(rowAt(items, 200), null);
  assert.deepEqual(rowAt(items, 335), { id: 5 });
  assert.equal(rowAt(items, 336), null);
  assert.equal(rowAt(items, -1), null);
  assert.equal(rowAt([], 10), null);
});

test("hoveredRow: the row under the pointer, from the list's box", () => {
  assert.deepEqual(at(300, 50 + 30), { id: 1 });
  assert.deepEqual(at(300, 50 + 100), { id: 2 });
  assert.equal(at(300, 50 + 10), null, "a day header is never hovered");
});

test("hoveredRow: a scroll under a resting pointer moves the hover to the row now under it", () => {
  assert.deepEqual(at(300, 50 + 30), { id: 1 });
  assert.deepEqual(at(300, 50 + 30, { scrollTop: 56 }), { id: 2 });
  assert.deepEqual(at(300, 50 + 30, { scrollTop: 250 }), { id: 5 });
});

test("hoveredRow: nothing outside the list's box, even over rows scrolled out of it", () => {
  assert.equal(at(99, 80), null);
  assert.equal(at(500, 80), null, "the right edge is the scroll bar's");
  assert.equal(at(300, 49), null);
  // Row 5 lies at 280 to 336, below the box's 200 px; its place on screen is not the list.
  assert.equal(at(300, 250 + 40), null);
});

test("hoveredRow: nothing while the pointer is over something else, unknown, or hover is paused", () => {
  assert.equal(at(300, 80, { over: false }), null, "a menu or the reading pane on top of the list");
  assert.equal(hoveredRow({ pointer: null, over: true, box, scrollTop: 0, items, paused: false }), null);
  assert.equal(at(300, 80, { paused: true }), null, "after a list key, or while rows are dragged");
});
