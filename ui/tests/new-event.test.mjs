// Unit tests for the calendar a new event starts in (card ux-89).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  NEW_EVENT_KEYS,
  calendarNote,
  fallbackCalendar,
  isNewEventKey,
  loadNewEventPrefs,
  pickCalendar,
  saveLastUsedCalendar,
  saveNewEventTarget,
  unavailableText,
} from "../src/calendar/newEvent.ts";

const cal = (id, name, o = {}) => ({ id, name, isDefault: false, mayWrite: true, ...o });
const list = [cal(1, "Calendar", { isDefault: true }), cal(2, "Team"), cal(3, "Holidays", { mayWrite: false }), cal(4, "Family")];
const last = { target: { kind: "last" }, lastUsed: null };
const store = () => {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, v), m };
};

test("fallback is the writable default, then the first writable calendar", () => {
  assert.equal(fallbackCalendar(list)?.id, 1);
  assert.equal(fallbackCalendar([cal(5, "A", { isDefault: true, mayWrite: false }), cal(6, "B")])?.id, 6);
  assert.equal(fallbackCalendar([cal(5, "A", { mayWrite: false })]), null);
});

test("with nothing chosen yet the fallback is used", () => {
  const p = pickCalendar({ calendars: list, shown: new Set([1, 2]), fromGrid: false, prefs: last });
  assert.deepEqual(p, { id: 1, reason: "fallback", missing: null });
});

test("the calendar used last wins over the fallback while it can be written", () => {
  const prefs = { ...last, lastUsed: 2 };
  assert.equal(pickCalendar({ calendars: list, shown: new Set(), fromGrid: false, prefs }).reason, "last");
  assert.equal(pickCalendar({ calendars: list, shown: new Set(), fromGrid: false, prefs }).id, 2);
  // Read-only now, or gone: the fallback, without a notice.
  for (const gone of [3, 99]) {
    const p = pickCalendar({ calendars: list, shown: new Set(), fromGrid: false, prefs: { ...last, lastUsed: gone } });
    assert.deepEqual(p, { id: 1, reason: "fallback", missing: null });
  }
});

test("a fixed calendar wins over the one used last, even when hidden on the grid", () => {
  const prefs = { target: { kind: "fixed", id: 4, name: "Family" }, lastUsed: 2 };
  const p = pickCalendar({ calendars: list, shown: new Set([1]), fromGrid: false, prefs });
  assert.deepEqual(p, { id: 4, reason: "choice", missing: null });
});

test("a fixed calendar that is gone or read-only names itself for the notice", () => {
  for (const id of [99, 3]) {
    const prefs = { target: { kind: "fixed", id, name: "Old" }, lastUsed: 2 };
    const p = pickCalendar({ calendars: list, shown: new Set(), fromGrid: false, prefs });
    assert.deepEqual(p, { id: 1, reason: "fallback", missing: "Old" });
  }
});

test("the grid wins only with exactly one writable calendar shown", () => {
  const prefs = { target: { kind: "fixed", id: 4, name: "Family" }, lastUsed: null };
  assert.deepEqual(pickCalendar({ calendars: list, shown: new Set([2]), fromGrid: true, prefs }), { id: 2, reason: "grid", missing: null });
  // From the New event button the grid does not decide.
  assert.equal(pickCalendar({ calendars: list, shown: new Set([2]), fromGrid: false, prefs }).id, 4);
  // Two shown, or the one shown is read-only: Settings decides.
  assert.equal(pickCalendar({ calendars: list, shown: new Set([2, 4]), fromGrid: true, prefs }).id, 4);
  assert.equal(pickCalendar({ calendars: list, shown: new Set([3]), fromGrid: true, prefs }).id, 4);
});

test("no writable calendar gives none", () => {
  const ro = [cal(1, "A", { mayWrite: false })];
  assert.equal(pickCalendar({ calendars: ro, shown: new Set(), fromGrid: false, prefs: last }).id, null);
});

test("the choices are stored and read back; bad values give the default", () => {
  const s = store();
  assert.deepEqual(loadNewEventPrefs(() => s), { target: { kind: "last" }, lastUsed: null });
  saveNewEventTarget(() => s, { kind: "fixed", id: 7, name: "Team" });
  saveLastUsedCalendar(() => s, 9);
  assert.deepEqual(loadNewEventPrefs(() => s), { target: { kind: "fixed", id: 7, name: "Team" }, lastUsed: 9 });
  saveNewEventTarget(() => s, { kind: "last" });
  assert.equal(loadNewEventPrefs(() => s).target.kind, "last");
  s.setItem(NEW_EVENT_KEYS.target, "{oops");
  s.setItem(NEW_EVENT_KEYS.last, "-3");
  assert.deepEqual(loadNewEventPrefs(() => s), { target: { kind: "last" }, lastUsed: null });
  assert.deepEqual(loadNewEventPrefs(() => ({ getItem: () => { throw new Error("blocked"); }, setItem() {} })), {
    target: { kind: "last" },
    lastUsed: null,
  });
  assert.ok(isNewEventKey(NEW_EVENT_KEYS.last) && isNewEventKey(null) && !isNewEventKey("calendarView"));
});

test("the list explains the choice, the server default and read-only", () => {
  const fixed = { target: { kind: "fixed", id: 2, name: "Team" }, lastUsed: 4 };
  assert.equal(calendarNote(list[1], fixed), "Your choice in Settings");
  assert.equal(calendarNote(list[3], fixed), null);
  assert.equal(calendarNote(list[0], fixed), "Default on the server");
  assert.equal(calendarNote(list[3], { ...last, lastUsed: 4 }), "Used last");
  assert.equal(calendarNote(list[2], last), "Read-only");
  assert.equal(calendarNote(cal(1, "Calendar", { isDefault: true }), { ...last, lastUsed: 1 }), "Used last · Default on the server");
});

test("the notice for a missing calendar", () => {
  assert.equal(unavailableText("Team", "Calendar (Work)"), "Team is no longer available. New events go to Calendar (Work) for now.");
  assert.match(unavailableText("Team", null), /no calendar can take new events/);
});
