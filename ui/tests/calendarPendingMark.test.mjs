// Unit tests for the quiet pending mark (card ux-116). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { PENDING_MARK_AFTER_MS, PendingMarks } from "../src/calendar/pendingMark.ts";

test("a change that is only just pending shows no mark and asks for a check at the threshold", () => {
  const marks = new PendingMarks();
  assert.deepEqual(marks.update(["a"], 1000), { shown: [], nextIn: PENDING_MARK_AFTER_MS });
});

test("the mark appears once the change has waited the threshold", () => {
  const marks = new PendingMarks();
  marks.update(["a"], 1000);
  assert.deepEqual(marks.update(["a"], 1000 + PENDING_MARK_AFTER_MS - 1), { shown: [], nextIn: 1 });
  assert.deepEqual(marks.update(["a"], 1000 + PENDING_MARK_AFTER_MS), { shown: ["a"], nextIn: null });
});

test("a change confirmed in time never shows and is forgotten", () => {
  const marks = new PendingMarks();
  marks.update(["a"], 0);
  assert.deepEqual(marks.update([], 500), { shown: [], nextIn: null });
  // Pending again later: the wait starts over.
  assert.deepEqual(marks.update(["a"], 5000), { shown: [], nextIn: PENDING_MARK_AFTER_MS });
});

test("events are timed separately and the next check is for the earliest", () => {
  const marks = new PendingMarks();
  marks.update(["a"], 0);
  const r = marks.update(["b", "a"], 1500);
  assert.deepEqual(r, { shown: [], nextIn: 500 });
  assert.deepEqual(marks.update(["b", "a"], 2000), { shown: ["a"], nextIn: 1500 });
  assert.deepEqual(marks.update(["b", "a"], 3500), { shown: ["a", "b"], nextIn: null });
});
