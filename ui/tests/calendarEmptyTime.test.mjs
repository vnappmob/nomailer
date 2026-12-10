// Unit tests for clicks, typing and the menu on empty calendar time
// (card ux-117). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DAY_EVENT_START,
  clickSlot,
  dayRange,
  emptyMenu,
  hintFits,
  inSlot,
  isMenuKey,
  moveCell,
  shiftClickSlot,
  slotHint,
  startsEvent,
} from "../src/calendar/emptyTime.ts";

const key = (k, mods = {}) => ({ key: k, altKey: false, shiftKey: false, ctrlKey: false, metaKey: false, ...mods });
const clock = (h, m = 0) => new Date(2000, 0, 1, h, m).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

test("a click selects the half hour under the pointer, rounded down", () => {
  assert.deepEqual(clickSlot(3, 10 * 60 + 17), { day: 3, start: 600, end: 630 });
  assert.deepEqual(clickSlot(3, 10 * 60 + 45), { day: 3, start: 630, end: 660 });
  assert.deepEqual(clickSlot(0, 1439), { day: 0, start: 1410, end: 1440 });
});

test("Shift+click extends the selection within the day, either way", () => {
  const a = clickSlot(3, 600);
  assert.deepEqual(shiftClickSlot(a, a, 3, 11 * 60 + 5), { day: 3, start: 600, end: 690 });
  assert.deepEqual(shiftClickSlot(a, a, 3, 9 * 60), { day: 3, start: 540, end: 630 });
  // From the anchor, not from the range already made: going back shrinks it.
  const range = { day: 3, start: 600, end: 690 };
  assert.deepEqual(shiftClickSlot(a, range, 3, 615), { day: 3, start: 600, end: 630 });
});

test("Shift+click on another day only moves the selection to that day", () => {
  const a = clickSlot(3, 600);
  const range = { day: 3, start: 600, end: 690 };
  assert.deepEqual(shiftClickSlot(a, range, 1, 900), { day: 1, start: 600, end: 690 });
  // Nothing selected yet: a plain selection.
  assert.deepEqual(shiftClickSlot(null, null, 2, 905), { day: 2, start: 900, end: 930 });
});

test("a right-click inside the range keeps it", () => {
  const range = { day: 3, start: 600, end: 690 };
  assert.equal(inSlot(range, 3, 650), true);
  assert.equal(inSlot(range, 3, 690), false);
  assert.equal(inSlot(range, 2, 650), false);
  assert.equal(inSlot(null, 3, 650), false);
});

test("the all-day row selects a day, Shift+click a range of days from the anchor", () => {
  assert.deepEqual(dayRange(null, 2, false), { anchor: 2, first: 2, last: 2 });
  assert.deepEqual(dayRange(2, 4, true), { anchor: 2, first: 2, last: 4 });
  assert.deepEqual(dayRange(2, 0, true), { anchor: 2, first: 0, last: 2 });
  assert.deepEqual(dayRange(2, 4, false), { anchor: 4, first: 4, last: 4 });
});

test("the hint names the length of a range and needs half an hour of room", () => {
  assert.equal(slotHint({ day: 0, start: 600, end: 630 }), "Type to add an event");
  assert.equal(slotHint({ day: 0, start: 600, end: 690 }), "Type to add an event · 1 h 30 min");
  assert.equal(hintFits({ day: 0, start: 600, end: 615 }), false);
  assert.equal(hintFits({ day: 0, start: 600, end: 630 }), true);
});

test("the time grid's menu: the day, New event at the slot's time first", () => {
  const day = new Date(2026, 10, 26);
  const m = emptyMenu("timed", { day, start: 12 * 60 + 30, end: 13 * 60, writable: true });
  assert.equal(m.heading, day.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" }));
  assert.deepEqual(
    m.rows.map((r) => [r.label, r.command, r.primary]),
    [
      [`New event at ${clock(12, 30)}`, "event", true],
      ["New all-day event", "allday", false],
      ["New meeting", "meeting", false],
    ],
  );
  assert.equal(m.disabled, false);
});

test("a range names its times in the heading and the first row", () => {
  const day = new Date(2026, 10, 26);
  const m = emptyMenu("timed", { day, start: 600, end: 690, writable: true });
  assert.match(m.heading, new RegExp(`${clock(10)} – ${clock(11, 30)}$`));
  assert.equal(m.rows[0].label, `New event ${clock(10)} – ${clock(11, 30)}`);
});

test("the all-day row's menu puts New all-day event first; Month's New event notes 09:00", () => {
  const day = new Date(2026, 10, 26);
  const a = emptyMenu("allday", { day, writable: true });
  assert.deepEqual(a.rows.map((r) => r.command), ["allday", "event", "meeting"]);
  assert.equal(a.rows[1].label, `New event at ${clock(9)}`);
  const m = emptyMenu("month", { day, writable: true });
  assert.deepEqual(m.rows.map((r) => [r.label, r.command, r.primary]), [
    ["New event", "event", true],
    ["New all-day event", "allday", false],
    ["New meeting", "meeting", false],
  ]);
  assert.equal(m.rows[0].note, clock(9));
  assert.equal(DAY_EVENT_START, 540);
});

test("read-only calendars: every row is disabled and the heading says why", () => {
  const m = emptyMenu("month", { day: new Date(2026, 10, 26), writable: false });
  assert.equal(m.disabled, true);
  assert.match(m.heading, / · Read-only calendars$/);
});

test("the arrow keys move a month cell by a day or a week, inside the view", () => {
  assert.equal(moveCell(10, "ArrowRight", 42), 11);
  assert.equal(moveCell(10, "ArrowLeft", 42), 9);
  assert.equal(moveCell(10, "ArrowDown", 42), 17);
  assert.equal(moveCell(3, "ArrowUp", 42), 0);
  assert.equal(moveCell(41, "ArrowRight", 42), 41);
  assert.equal(moveCell(10, "Enter", 42), null);
});

test("typing a character or Enter starts an event; shortcuts and the menu keys do not", () => {
  assert.equal(startsEvent(key("c")), true);
  assert.equal(startsEvent(key("C", { shiftKey: true })), true);
  assert.equal(startsEvent(key("Enter")), true);
  assert.equal(startsEvent(key("c", { metaKey: true })), false);
  assert.equal(startsEvent(key("c", { ctrlKey: true })), false);
  assert.equal(startsEvent(key("c", { altKey: true })), false);
  assert.equal(startsEvent(key("ArrowUp")), false);
  assert.equal(isMenuKey(key("F10", { shiftKey: true })), true);
  assert.equal(isMenuKey(key("ContextMenu")), true);
  assert.equal(isMenuKey(key("F10")), false);
});
