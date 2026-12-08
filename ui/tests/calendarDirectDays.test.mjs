// Unit tests for the whole-day arithmetic of direct manipulation in Month and
// the all-day row (card ux-114, slice 2). Run with `npm --prefix ui test`.
// The clock is a zone with summer time, set before any date is made.
process.env.TZ = "America/New_York";

import assert from "node:assert/strict";
import { test } from "node:test";
import { cellAt, daysBetween, daysText, extendRange, shiftMs, spanLabel, spanRange } from "../src/calendar/direct.ts";

const GRID = { left: 100, top: 50, width: 700, cellHeight: 100 };

test("a point maps to the cell under it, in reading order", () => {
  assert.equal(cellAt(110, 60, GRID, 7, 5), 0);
  assert.equal(cellAt(799, 60, GRID, 7, 5), 6);
  assert.equal(cellAt(110, 160, GRID, 7, 5), 7);
  assert.equal(cellAt(350, 355, GRID, 7, 5), 3 * 7 + 2);
});

test("a point outside the grid counts as the nearest cell", () => {
  assert.equal(cellAt(20, 10, GRID, 7, 5), 0);
  assert.equal(cellAt(900, 10, GRID, 7, 5), 6);
  assert.equal(cellAt(20, 900, GRID, 7, 5), 4 * 7);
  assert.equal(cellAt(900, 900, GRID, 7, 5), 4 * 7 + 6);
});

test("an empty grid maps to cell 0", () => {
  assert.equal(cellAt(10, 10, { ...GRID, width: 0 }, 7, 5), 0);
  assert.equal(cellAt(10, 10, GRID, 0, 5), 0);
});

test("days between two dates are whole calendar days across summer time and month ends", () => {
  // 2026-03-08 is the spring change in New York (a 23-hour day), 2026-11-01 the autumn one (25 hours).
  assert.equal(daysBetween(new Date(2026, 2, 7, 12), new Date(2026, 2, 9, 12)), 2);
  assert.equal(daysBetween(new Date(2026, 2, 7, 0), new Date(2026, 2, 9, 0)), 2);
  assert.equal(daysBetween(new Date(2026, 10, 1, 23), new Date(2026, 10, 3, 1)), 2);
  assert.equal(daysBetween(new Date(2026, 0, 30), new Date(2026, 1, 2)), 3);
  assert.equal(daysBetween(new Date(2026, 1, 28), new Date(2026, 2, 1)), 1);
  assert.equal(daysBetween(new Date(2028, 1, 28), new Date(2028, 2, 1)), 2);
  assert.equal(daysBetween(new Date(2026, 11, 31), new Date(2026, 11, 29)), -2);
});

test("whole days keep the time of day across a change to summer time", () => {
  const before = new Date(2026, 2, 7, 14, 0).getTime();
  const moved = shiftMs(before, 2 * 86_400);
  assert.equal(new Date(moved).getDate(), 9);
  assert.equal(new Date(moved).getHours(), 14);
  const back = shiftMs(moved, -2 * 86_400);
  assert.equal(back, before);
});

test("whole days keep the time of day across the change back", () => {
  const before = new Date(2026, 9, 31, 9, 30).getTime();
  const moved = shiftMs(before, 3 * 86_400);
  assert.equal(new Date(moved).getDate(), 3);
  assert.equal(new Date(moved).getMonth(), 10);
  assert.equal(new Date(moved).getHours(), 9);
  assert.equal(new Date(moved).getMinutes(), 30);
});

test("days with minutes: the days by the calendar, the minutes as they are", () => {
  const start = new Date(2026, 2, 7, 10, 0).getTime();
  const moved = shiftMs(start, 86_400 + 30 * 60);
  assert.equal(new Date(moved).getDate(), 8);
  assert.equal(new Date(moved).getHours(), 10);
  assert.equal(new Date(moved).getMinutes(), 30);
  assert.equal(shiftMs(start, 15 * 60), start + 15 * 60_000);
  assert.equal(shiftMs(start, -86_400 - 15 * 60), shiftMs(shiftMs(start, -86_400), -15 * 60));
});

test("an all-day event moved across the month end lands on the right dates", () => {
  const start = new Date(2026, 0, 30).getTime();
  const end = new Date(2026, 0, 31).getTime();
  assert.equal(shiftMs(start, 3 * 86_400), new Date(2026, 1, 2).getTime());
  assert.equal(shiftMs(end, 3 * 86_400), new Date(2026, 1, 3).getTime());
});

test("a drag across days makes the range from the pressed day to the pointer, in either direction", () => {
  assert.deepEqual(spanRange(14, 16), { first: 14, last: 16 });
  assert.deepEqual(spanRange(16, 14), { first: 14, last: 16 });
  assert.deepEqual(spanRange(9, 9), { first: 9, last: 9 });
});

test("dragging the right end keeps the first day and at least one day", () => {
  assert.deepEqual(extendRange("right", 0, 1, 3, 0, 4), { first: 0, last: 3 });
  assert.deepEqual(extendRange("right", 1, 3, 0, 0, 4), { first: 1, last: 1 });
  assert.deepEqual(extendRange("right", 1, 3, 9, 0, 4), { first: 1, last: 4 });
});

test("dragging the left end keeps the last day and at least one day", () => {
  assert.deepEqual(extendRange("left", 2, 4, 0, 0, 4), { first: 0, last: 4 });
  assert.deepEqual(extendRange("left", 2, 4, 4, 0, 4), { first: 4, last: 4 });
  assert.deepEqual(extendRange("left", 2, 4, -3, 0, 4), { first: 0, last: 4 });
});

test("an end of a bar already outside the view is not pulled back into it", () => {
  // The bar's last day is past the view (index 6 in a view that ends at 4): the right end can stay.
  assert.deepEqual(extendRange("right", 1, 6, 6, 0, 4), { first: 1, last: 6 });
  // The left end can only be dragged by someone who sees it, but if it is outside the view it stays at most where it was.
  assert.deepEqual(extendRange("left", -2, 3, -2, 0, 4), { first: -2, last: 3 });
});

test("days are counted in words", () => {
  assert.equal(daysText(1), "1 day");
  assert.equal(daysText(3), "3 days");
  assert.equal(daysText(-2), "2 days");
});

test("a span is labelled with the month once, or on both ends when it differs", () => {
  const same = spanLabel(new Date(2026, 10, 9), new Date(2026, 10, 11));
  assert.match(same, /9/);
  assert.match(same, /11/);
  assert.match(same, /Nov/);
  assert.equal(same.match(/Nov/g)?.length, 1);
  const across = spanLabel(new Date(2026, 9, 30), new Date(2026, 10, 2));
  assert.match(across, /Oct/);
  assert.match(across, /Nov/);
  assert.equal(spanLabel(new Date(2026, 10, 9), new Date(2026, 10, 9)), new Date(2026, 10, 9).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" }));
});
