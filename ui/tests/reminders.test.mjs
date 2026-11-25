// Unit tests for the Reminders window's logic. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_SNOOZE, SNOOZE_CHOICES, dueIn, select, snoozeUntil, span } from "../src/reminders/logic.ts";

const MIN = 60_000;
const choice = (id) => SNOOZE_CHOICES.find((c) => c.id === id);

test("spans are rounded down to the largest unit", () => {
  assert.equal(span(30_000), "less than a minute");
  assert.equal(span(MIN), "1 minute");
  assert.equal(span(15 * MIN + 59_000), "15 minutes");
  assert.equal(span(60 * MIN), "1 hour");
  assert.equal(span(4 * 60 * MIN + 1), "4 hours");
  assert.equal(span(25 * 60 * MIN), "1 day");
  assert.equal(span(-3 * 24 * 60 * MIN), "3 days");
});

test("Due in counts down to the start and then reports how overdue the event is", () => {
  const start = 1_000_000_000;
  assert.deepEqual(dueIn(start - 15 * MIN, start), { text: "15 minutes", overdue: false });
  assert.deepEqual(dueIn(start - 20_000, start), { text: "Now", overdue: false });
  assert.deepEqual(dueIn(start + 20_000, start), { text: "Now", overdue: false });
  assert.deepEqual(dueIn(start + 4 * 60 * MIN, start), { text: "4 hours overdue", overdue: true });
});

test("a snooze counts from now or from the start", () => {
  const now = 1_000_000_000;
  const start = now + 30 * MIN;
  assert.equal(snoozeUntil(choice("after-10"), now, start), now + 10 * MIN);
  assert.equal(snoozeUntil(choice("after-1440"), now, start), now + 1440 * MIN);
  assert.equal(snoozeUntil(choice("before-5"), now, start), start - 5 * MIN);
  assert.equal(snoozeUntil(choice("before-0"), now, start), start);
  assert.equal(DEFAULT_SNOOZE, "before-5");
});

test("a snooze relative to a start that has passed does not come due at once", () => {
  const now = 1_000_000_000;
  assert.equal(snoozeUntil(choice("before-5"), now, now - 60 * MIN), now + 5 * MIN);
  assert.equal(snoozeUntil(choice("before-0"), now, now - 1), now + 5 * MIN);
  // Five minutes before a start that is only three minutes away is also past.
  assert.equal(snoozeUntil(choice("before-5"), now, now + 3 * MIN), now + 5 * MIN);
});

test("clicking selects one row; with a modifier it toggles or extends", () => {
  let s = select(new Set(), 1, null, { shift: false, toggle: false });
  assert.deepEqual([...s.selected], [1]);
  s = select(s.selected, 3, s.anchor, { shift: true, toggle: false });
  assert.deepEqual([...s.selected].sort(), [1, 2, 3]);
  s = select(s.selected, 2, s.anchor, { shift: false, toggle: true });
  assert.deepEqual([...s.selected].sort(), [1, 3]);
  s = select(s.selected, 0, s.anchor, { shift: false, toggle: false });
  assert.deepEqual([...s.selected], [0]);
});
