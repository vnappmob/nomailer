// Unit tests for the contact list order, the Settings helpers of the work
// week, and the event time label of "Upcoming events" (card p4-12). Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_SORT,
  indexLetter,
  loadContactSort,
  saveContactSort,
  sortContacts,
  sortKey,
} from "../src/lib/contactPrefs.ts";
import {
  DEFAULT_WORK_HOURS,
  loadCalendarPrefs,
  minutesToTime,
  saveCalendarPrefs,
  timeToMinutes,
  toggleWorkDay,
  workHoursProblem,
} from "../src/calendar/prefs.ts";
import { eventWhen } from "../src/lib/format.ts";

const row = (name, given, surname) => ({ id: 1, name, given, surname, subtitle: "" });

function memory(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => void map.set(k, String(v)),
    map,
  };
}

test("by first name the order is the display name; by last name the surname leads", () => {
  const rows = [row("Casey Sample", "Casey", "Sample"), row("Avery Zed", "Avery", "Zed"), row("Blake Example", "Blake", "Example")];
  assert.deepEqual(sortContacts(rows, "first").map((r) => r.given), ["Avery", "Blake", "Casey"]);
  assert.deepEqual(sortContacts(rows, "last").map((r) => r.surname), ["Example", "Sample", "Zed"]);
});

test("a card without a surname is placed by its name; ties keep the list order", () => {
  const rows = [row("Zoe", "Zoe", ""), row("Acme Co", "", ""), row("Al Example", "Al", "Example")];
  assert.equal(sortKey(rows[1], "last"), "Acme Co");
  assert.deepEqual(sortContacts(rows, "last").map((r) => r.name), ["Acme Co", "Al Example", "Zoe"]);
  const same = [{ ...row("Sam Lee", "Sam", "Lee"), id: 1 }, { ...row("Sam Lee", "Sam", "Lee"), id: 2 }];
  assert.deepEqual(sortContacts(same, "last").map((r) => r.id), [1, 2]);
});

test("sorting ignores case and accents' weight, and keeps digits together", () => {
  const rows = [row("beta", "", ""), row("Alpha", "", ""), row("10 Downing", "", ""), row("2 Fast", "", "")];
  assert.deepEqual(sortContacts(rows, "first").map((r) => r.name), ["2 Fast", "10 Downing", "Alpha", "beta"]);
});

test("the index letter follows the sort key and groups non-letters under #", () => {
  assert.equal(indexLetter(sortKey(row("Avery Zed", "Avery", "Zed"), "first")), "A");
  assert.equal(indexLetter(sortKey(row("Avery Zed", "Avery", "Zed"), "last")), "Z");
  assert.equal(indexLetter("élan"), "É");
  assert.equal(indexLetter("42 Main"), "#");
  assert.equal(indexLetter(""), "#");
});

test("the contact sort is stored, defaults to first name and survives bad storage", () => {
  const s = memory();
  assert.equal(loadContactSort(() => s), DEFAULT_SORT);
  saveContactSort(() => s, "last");
  assert.equal(loadContactSort(() => s), "last");
  assert.equal(loadContactSort(() => memory({ contactsSortBy: "nonsense" })), "first");
  const broken = () => {
    throw new Error("blocked");
  };
  assert.equal(loadContactSort(broken), "first");
  assert.doesNotThrow(() => saveContactSort(broken, "last"));
});

test("work hours convert to and from time field values", () => {
  assert.equal(minutesToTime(8 * 60), "08:00");
  assert.equal(minutesToTime(17 * 60 + 5), "17:05");
  assert.equal(minutesToTime(24 * 60), "23:59");
  assert.equal(timeToMinutes("08:30"), 510);
  assert.equal(timeToMinutes("8:30"), 510);
  assert.equal(timeToMinutes("24:00"), null);
  assert.equal(timeToMinutes("12:60"), null);
  assert.equal(timeToMinutes("noon"), null);
});

test("work hours must end after they start; days toggle in order", () => {
  assert.equal(workHoursProblem(DEFAULT_WORK_HOURS), null);
  assert.match(workHoursProblem({ ...DEFAULT_WORK_HOURS, start: 600, end: 600 }), /after/);
  assert.match(workHoursProblem({ ...DEFAULT_WORK_HOURS, start: 700, end: 600 }), /after/);
  assert.deepEqual(toggleWorkDay([1, 2, 3, 4, 5], 6), [1, 2, 3, 4, 5, 6]);
  assert.deepEqual(toggleWorkDay([1, 2, 3, 4, 5], 3), [1, 2, 4, 5]);
  assert.deepEqual(toggleWorkDay([1, 5], 0), [0, 1, 5]);
  assert.deepEqual(toggleWorkDay([], 2), [2]);
});

test("what the Settings page saves is what the calendar reads", () => {
  const s = memory();
  const prefs = { workHours: { start: 7 * 60 + 30, end: 16 * 60, days: [0, 2, 3] }, weekNumbers: true, weekStart: 6 };
  saveCalendarPrefs(() => s, prefs);
  assert.deepEqual(loadCalendarPrefs(() => s), prefs);
  // No work days at all is a choice the calendar accepts (nothing is shaded as work).
  saveCalendarPrefs(() => s, { ...prefs, workHours: { ...prefs.workHours, days: [] } });
  assert.deepEqual(loadCalendarPrefs(() => s).workHours.days, []);
});

test("an event's time is Today, Tomorrow, a weekday or a date, with its time range", () => {
  const now = new Date(2027, 2, 1, 9, 0); // Monday 1 March 2027
  const at = (y, m, d, h, min) => new Date(y, m - 1, d, h, min).getTime();
  const hit = (start, end, allDay = false) => ({ start, end, allDay });
  const clock = (h, min) => new Date(2027, 2, 1, h, min).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  assert.equal(eventWhen(hit(at(2027, 3, 1, 10, 30), at(2027, 3, 1, 11, 30)), now), `Today ${clock(10, 30)}–${clock(11, 30)}`);
  assert.match(eventWhen(hit(at(2027, 3, 2, 14, 0), at(2027, 3, 2, 15, 0)), now), /^Tomorrow /);
  assert.equal(eventWhen(hit(at(2027, 3, 2, 0, 0), at(2027, 3, 3, 0, 0), true), now), "Tomorrow");
  const later = eventWhen(hit(at(2027, 3, 20, 9, 0), at(2027, 3, 20, 10, 0)), now);
  assert.ok(!later.startsWith("Today") && !later.startsWith("Tomorrow") && later.includes("–"));
});
