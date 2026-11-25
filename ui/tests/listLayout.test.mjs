// Unit tests for the message list layout; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { HEADER_HEIGHT, dateGroup, inDateOrder, layout, visibleRange } from "../src/lib/listLayout.ts";

// Thursday 2026-11-19, 15:00 local time.
const now = new Date(2026, 10, 19, 15, 0);
const at = (...args) => new Date(...args).getTime() / 1000;

test("messages fall into Outlook's day groups, weeks starting on Monday", () => {
  assert.equal(dateGroup(at(2026, 10, 19, 0, 1), now), "Today");
  assert.equal(dateGroup(at(2026, 10, 18, 23, 59), now), "Yesterday");
  assert.equal(dateGroup(at(2026, 10, 16, 8), now), "Earlier this week"); // Monday
  assert.equal(dateGroup(at(2026, 10, 15, 23), now), "Last week"); // Sunday
  assert.equal(dateGroup(at(2026, 10, 9, 0), now), "Last week"); // the Monday before
  assert.equal(dateGroup(at(2026, 10, 8, 12), now), "Earlier this month");
  assert.equal(dateGroup(at(2026, 9, 31), now), "Last month");
  assert.equal(dateGroup(at(2026, 8, 30), now), "Older");
  assert.equal(dateGroup(null, now), "No date");
});

test("on a Monday, yesterday is last week's Sunday and is shown as Yesterday", () => {
  const monday = new Date(2026, 10, 16, 9);
  assert.equal(dateGroup(at(2026, 10, 15, 12), monday), "Yesterday");
  assert.equal(dateGroup(at(2026, 10, 14, 12), monday), "Last week");
});

test("date order allows equal dates and undated rows only at the end", () => {
  assert.equal(inDateOrder([5, 5, 3, null, null]), true);
  assert.equal(inDateOrder([3, 5]), false);
  assert.equal(inDateOrder([null, 3]), false);
  assert.equal(inDateOrder([]), true);
});

const rows = [
  { id: 1, d: at(2026, 10, 19, 10) },
  { id: 2, d: at(2026, 10, 19, 9) },
  { id: 3, d: at(2026, 10, 18, 9) },
  { id: 4, d: at(2026, 8, 1) },
];

test("a header precedes each group and rows keep a fixed height", () => {
  const l = layout(rows, (r) => r.d, 56, true, now);
  assert.deepEqual(
    l.items.map((i) => (i.kind === "header" ? i.label : i.row.id)),
    ["Today", 1, 2, "Yesterday", 3, "Older", 4],
  );
  assert.deepEqual(l.rowTop, [HEADER_HEIGHT, HEADER_HEIGHT + 56, 2 * HEADER_HEIGHT + 112, 3 * HEADER_HEIGHT + 168]);
  assert.equal(l.height, 3 * HEADER_HEIGHT + 4 * 56);
});

test("without grouping, or out of date order, there are no headers", () => {
  assert.equal(layout(rows, (r) => r.d, 56, false, now).height, 4 * 56);
  const shuffled = [rows[2], rows[0]];
  const l = layout(shuffled, (r) => r.d, 56, true, now);
  assert.equal(l.items.every((i) => i.kind === "row"), true);
  assert.deepEqual(l.rowTop, [0, 56]);
});

test("the visible range covers the viewport plus the overscan", () => {
  const many = Array.from({ length: 1000 }, (_, i) => ({ id: i, d: at(2026, 10, 19, 12) - i }));
  const l = layout(many, (r) => r.d, 50, true, now);
  // Item 0 is the header (0..28); row k is item k + 1 at 28 + 50k.
  const [first, last] = visibleRange(l.items, 28 + 50 * 100, 500, 0);
  assert.equal(first, 101);
  assert.equal(last, 112);
  assert.deepEqual(visibleRange(l.items, 0, 100, 5), [0, 8]);
  assert.deepEqual(visibleRange([], 0, 100, 5), [0, 0]);
});
