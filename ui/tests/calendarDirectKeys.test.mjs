// Unit tests for the keyboard side of direct manipulation on the calendar
// (card ux-114, slice 3). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  NO_EDIT,
  applyStep,
  dayBounds,
  editSeconds,
  eventKeyStep,
  firstSlot,
  isNoEdit,
  isPlainArrow,
  moveSlot,
  nextInOrder,
  nextStop,
  timedBounds,
} from "../src/calendar/directKeys.ts";

const key = (k, mods = {}) => ({ key: k, altKey: false, shiftKey: false, ctrlKey: false, metaKey: false, ...mods });

test("Option+Up and Down move a timed event 15 minutes, in Month a week, not in the all-day row", () => {
  assert.deepEqual(eventKeyStep(key("ArrowDown", { altKey: true }), true, "timed"), { kind: "move", minutes: 15, days: 0 });
  assert.deepEqual(eventKeyStep(key("ArrowUp", { altKey: true }), true, "timed"), { kind: "move", minutes: -15, days: 0 });
  assert.deepEqual(eventKeyStep(key("ArrowDown", { altKey: true }), true, "month"), { kind: "move", minutes: 0, days: 7 });
  assert.equal(eventKeyStep(key("ArrowDown", { altKey: true }), true, "allday"), null);
});

test("Option+Left and Right are the period keys: they never move an event", () => {
  for (const mode of ["timed", "allday", "month"]) {
    assert.equal(eventKeyStep(key("ArrowLeft", { altKey: true }), true, mode), null);
    assert.equal(eventKeyStep(key("ArrowRight", { altKey: true }), false, mode), null);
  }
});

test("Cmd+Option+Left and Right (Ctrl+Alt elsewhere) move a day in every view", () => {
  for (const mode of ["timed", "allday", "month"]) {
    assert.deepEqual(eventKeyStep(key("ArrowRight", { altKey: true, metaKey: true }), true, mode), { kind: "move", minutes: 0, days: 1 });
    assert.deepEqual(eventKeyStep(key("ArrowLeft", { altKey: true, ctrlKey: true }), false, mode), { kind: "move", minutes: 0, days: -1 });
  }
  // The other platform's modifier does not count: Ctrl+Option on a Mac is not the move key.
  assert.equal(eventKeyStep(key("ArrowRight", { altKey: true, ctrlKey: true }), true, "timed"), null);
  assert.equal(eventKeyStep(key("ArrowRight", { altKey: true, metaKey: true }), false, "timed"), null);
  assert.equal(eventKeyStep(key("ArrowUp", { altKey: true, metaKey: true }), true, "timed"), null);
});

test("Shift+Option+Up and Down change the end of a timed event; Left and Right the last day of a bar", () => {
  assert.deepEqual(eventKeyStep(key("ArrowDown", { altKey: true, shiftKey: true }), true, "timed"), { kind: "length", amount: 15 });
  assert.deepEqual(eventKeyStep(key("ArrowUp", { altKey: true, shiftKey: true }), false, "timed"), { kind: "length", amount: -15 });
  assert.equal(eventKeyStep(key("ArrowLeft", { altKey: true, shiftKey: true }), true, "timed"), null);
  assert.deepEqual(eventKeyStep(key("ArrowRight", { altKey: true, shiftKey: true }), true, "allday"), { kind: "length", amount: 1 });
  assert.equal(eventKeyStep(key("ArrowDown", { altKey: true, shiftKey: true }), true, "allday"), null);
  assert.equal(eventKeyStep(key("ArrowDown", { altKey: true, shiftKey: true }), true, "month"), null);
});

test("without Option nothing moves an event, and other keys are ignored", () => {
  assert.equal(eventKeyStep(key("ArrowDown"), true, "timed"), null);
  assert.equal(eventKeyStep(key("ArrowDown", { shiftKey: true }), true, "timed"), null);
  assert.equal(eventKeyStep(key("a", { altKey: true }), true, "timed"), null);
  assert.equal(eventKeyStep(key("Enter", { altKey: true }), true, "timed"), null);
});

test("two presses of Option+Down are one change of 30 minutes", () => {
  const b = timedBounds(10 * 60, 11 * 60);
  const step = eventKeyStep(key("ArrowDown", { altKey: true }), true, "timed");
  const edit = applyStep(applyStep(NO_EDIT, step, b), step, b);
  assert.deepEqual(edit, { days: 0, minutes: 30, length: 0 });
  assert.deepEqual(editSeconds(edit, "timed"), { startBy: 1800, endBy: 1800 });
});

test("the key presses add up, and going back to the start is no change", () => {
  const b = timedBounds(600, 660);
  const down = { kind: "move", minutes: 15, days: 0 };
  const up = { kind: "move", minutes: -15, days: 0 };
  const edit = applyStep(applyStep(NO_EDIT, down, b), up, b);
  assert.equal(isNoEdit(edit), true);
  const mixed = applyStep(applyStep(NO_EDIT, { kind: "move", minutes: 0, days: 1 }, b), { kind: "length", amount: 15 }, b);
  assert.deepEqual(mixed, { days: 1, minutes: 0, length: 15 });
  assert.deepEqual(editSeconds(mixed, "timed"), { startBy: 86_400, endBy: 86_400 + 900 });
});

test("a timed event stops at the ends of the day when moved up or down, and keeps 15 minutes", () => {
  const early = timedBounds(15, 75);
  const up = { kind: "move", minutes: -15, days: 0 };
  assert.equal(applyStep(applyStep(NO_EDIT, up, early), up, early).minutes, -15);
  const late = timedBounds(1380, 1440);
  const down = { kind: "move", minutes: 15, days: 0 };
  assert.equal(applyStep(NO_EDIT, down, late).minutes, 0);
  const b = timedBounds(600, 630);
  const shorter = { kind: "length", amount: -15 };
  const once = applyStep(NO_EDIT, shorter, b);
  assert.equal(once.length, -15);
  assert.equal(applyStep(once, shorter, b).length, -15);
  const longer = { kind: "length", amount: 15 };
  const atEnd = timedBounds(1410, 1440);
  assert.equal(applyStep(NO_EDIT, longer, atEnd).length, 0);
});

test("a day move is not limited by the day, and a bar of days keeps at least one day", () => {
  const b = dayBounds(2);
  const left = { kind: "move", minutes: 0, days: -1 };
  assert.equal(applyStep(applyStep(NO_EDIT, left, b), left, b).days, -2);
  const shorter = { kind: "length", amount: -1 };
  const once = applyStep(NO_EDIT, shorter, b);
  assert.equal(once.length, -1);
  assert.equal(applyStep(once, shorter, b).length, -1);
  assert.deepEqual(editSeconds({ days: 1, minutes: 0, length: 2 }, "allday"), { startBy: 86_400, endBy: 86_400 + 2 * 86_400 });
  assert.deepEqual(editSeconds({ days: 7, minutes: 0, length: 0 }, "month"), { startBy: 7 * 86_400, endBy: 7 * 86_400 });
});

test("the slot cursor starts on a half hour and moves with the arrows", () => {
  const s = firstSlot(2, 9 * 60 + 10);
  assert.deepEqual(s, { day: 2, start: 540, end: 570 });
  assert.deepEqual(moveSlot(s, key("ArrowDown"), 5), { day: 2, start: 570, end: 600 });
  assert.deepEqual(moveSlot(s, key("ArrowUp"), 5), { day: 2, start: 510, end: 540 });
  assert.deepEqual(moveSlot(s, key("ArrowRight"), 5), { day: 3, start: 540, end: 570 });
  assert.equal(moveSlot({ day: 4, start: 540, end: 570 }, key("ArrowRight"), 5).day, 4);
  assert.equal(moveSlot({ day: 0, start: 540, end: 570 }, key("ArrowLeft"), 5).day, 0);
});

test("the slot cursor stays inside the day and Shift extends or shortens the range by 15 minutes", () => {
  assert.equal(moveSlot({ day: 0, start: 0, end: 30 }, key("ArrowUp"), 1).start, 0);
  assert.deepEqual(moveSlot({ day: 0, start: 1410, end: 1440 }, key("ArrowDown"), 1), { day: 0, start: 1410, end: 1440 });
  const s = { day: 1, start: 540, end: 570 };
  const longer = moveSlot(s, key("ArrowDown", { shiftKey: true }), 5);
  assert.deepEqual(longer, { day: 1, start: 540, end: 585 });
  assert.deepEqual(moveSlot(longer, key("ArrowUp", { shiftKey: true }), 5), s);
  assert.equal(moveSlot(s, key("ArrowUp", { shiftKey: true }), 5).end, 555);
  assert.equal(moveSlot({ ...s, end: 555 }, key("ArrowUp", { shiftKey: true }), 5).end, 555);
  assert.equal(moveSlot(s, key("ArrowLeft", { shiftKey: true }), 5), null);
});

test("the slot cursor ignores Option, Cmd and Ctrl, and other keys", () => {
  const s = { day: 1, start: 540, end: 570 };
  assert.equal(moveSlot(s, key("ArrowDown", { altKey: true }), 5), null);
  assert.equal(moveSlot(s, key("ArrowDown", { metaKey: true }), 5), null);
  assert.equal(moveSlot(s, key("ArrowDown", { ctrlKey: true }), 5), null);
  assert.equal(moveSlot(s, key("a"), 5), null);
});

test("arrow keys walk from one event to the next", () => {
  const stops = [
    { key: "a", day: 0, start: 540 },
    { key: "b", day: 0, start: 660 },
    { key: "c", day: 1, start: 600 },
    { key: "d", day: 1, start: 900 },
    { key: "e", day: 3, start: 120 },
  ];
  assert.equal(nextStop(stops, "a", "ArrowDown"), "b");
  assert.equal(nextStop(stops, "b", "ArrowDown"), null);
  assert.equal(nextStop(stops, "b", "ArrowUp"), "a");
  assert.equal(nextStop(stops, "a", "ArrowUp"), null);
  // To the next day, the event closest in time.
  assert.equal(nextStop(stops, "b", "ArrowRight"), "c");
  assert.equal(nextStop(stops, "a", "ArrowRight"), "c");
  // A day with no event is skipped.
  assert.equal(nextStop(stops, "d", "ArrowRight"), "e");
  assert.equal(nextStop(stops, "e", "ArrowRight"), null);
  assert.equal(nextStop(stops, "e", "ArrowLeft"), "c");
  assert.equal(nextStop(stops, "a", "ArrowLeft"), null);
  assert.equal(nextStop(stops, "zz", "ArrowLeft"), null);
});

test("in reading order Left and Up go back, Right and Down forward", () => {
  const keys = ["x", "y", "z"];
  assert.equal(nextInOrder(keys, "y", "ArrowRight"), "z");
  assert.equal(nextInOrder(keys, "y", "ArrowDown"), "z");
  assert.equal(nextInOrder(keys, "y", "ArrowLeft"), "x");
  assert.equal(nextInOrder(keys, "y", "ArrowUp"), "x");
  assert.equal(nextInOrder(keys, "z", "ArrowRight"), null);
  assert.equal(nextInOrder(keys, "x", "ArrowLeft"), null);
  assert.equal(nextInOrder(keys, "y", "a"), null);
});

test("a plain arrow has no modifier", () => {
  assert.equal(isPlainArrow(key("ArrowUp")), true);
  assert.equal(isPlainArrow(key("ArrowUp", { shiftKey: true })), false);
  assert.equal(isPlainArrow(key("ArrowUp", { altKey: true })), false);
  assert.equal(isPlainArrow(key("a")), false);
});
