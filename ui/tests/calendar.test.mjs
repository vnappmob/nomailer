// Unit tests for the calendar's date arithmetic and layout. Run with
// `npm --prefix ui test`; dates are built on the test machine's local clock.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addMonths,
  civilAdd,
  civilDiff,
  colourIndex,
  isAllDayLike,
  isoWeek,
  keepDays,
  layoutDay,
  localText,
  monthWeeks,
  onDay,
  repeatChoice,
  repeatFor,
  rowWeek,
  setWeekStart,
  startOfWeek,
  step,
  viewDays,
  weekdayOrder,
} from "../src/calendar/dates.ts";
import { KEYS as CAL_KEYS, loadCalendarPrefs, saveCalendarPrefs } from "../src/calendar/prefs.ts";

const d = (y, m, day, h = 0, min = 0) => new Date(y, m - 1, day, h, min);

test("weeks start on Monday and views cover the right days", () => {
  const sat = d(2026, 11, 21);
  assert.equal(localText(startOfWeek(sat)), "2026-11-16T00:00:00");
  assert.equal(viewDays("week", sat).length, 7);
  const work = viewDays("workweek", sat);
  assert.deepEqual([work[0].getDay(), work[4].getDay()], [1, 5]);
  assert.equal(localText(viewDays("day", d(2026, 11, 21, 15))[0]), "2026-11-21T00:00:00");
  const month = viewDays("month", sat);
  assert.equal(month.length % 7, 0);
  assert.equal(localText(month[0]), "2026-10-26T00:00:00");
  assert.equal(monthWeeks(sat).length, 6);
});

test("the days of the same period keep their array (rel-09)", () => {
  const thu = d(2026, 12, 10);
  const shown = viewDays("week", thu);
  assert.equal(keepDays(shown, viewDays("week", thu)), shown);
  assert.equal(keepDays(shown, viewDays("week", d(2026, 12, 12))), shown);
  const next = viewDays("week", d(2026, 12, 17));
  assert.equal(keepDays(shown, next), next);
  const work = viewDays("workweek", thu);
  assert.equal(keepDays(shown, work), work);
  assert.equal(keepDays(null, work), work);
});

test("stepping moves by the view's length", () => {
  const a = d(2026, 1, 31);
  assert.equal(localText(step("month", a, 1)), "2026-02-28T00:00:00");
  assert.equal(localText(addMonths(a, -2)), "2025-11-30T00:00:00");
  assert.equal(localText(step("week", a, -1)), "2026-01-24T00:00:00");
  assert.equal(localText(step("day", a, 1)), "2026-02-01T00:00:00");
});

test("civil arithmetic ignores the machine's zone", () => {
  assert.equal(civilAdd("2026-03-29T01:30:00", 3600), "2026-03-29T02:30:00");
  assert.equal(civilDiff("2026-11-21T09:00:00", "2026-11-22T10:30:00"), 91800);
});

test("overlapping events share the width", () => {
  const day = d(2026, 11, 23);
  const at = (h, m = 0) => d(2026, 11, 23, h, m).getTime();
  const placed = layoutDay(
    [
      { id: "a", start: at(9), end: at(10) },
      { id: "b", start: at(9, 30), end: at(11) },
      { id: "c", start: at(10), end: at(10, 30) },
      { id: "d", start: at(14), end: at(14, 5) },
    ],
    day,
  );
  const by = Object.fromEntries(placed.map((p) => [p.item.id, p]));
  assert.deepEqual([by.a.column, by.b.column, by.c.column], [0, 1, 0]);
  assert.deepEqual([by.a.columns, by.b.columns, by.c.columns], [2, 2, 2]);
  assert.equal(by.d.columns, 1);
  assert.equal(by.d.bottom - by.d.top, 20, "short events get a minimum height");
});

test("days, all-day rows, colours and repeat choices", () => {
  const day = d(2026, 11, 23);
  const next = d(2026, 11, 24).getTime();
  assert.equal(onDay({ start: next, end: next + 1 }, day), false);
  assert.equal(onDay({ start: day.getTime() - 1, end: day.getTime() + 1 }, day), true);
  assert.equal(isAllDayLike({ start: 0, end: 86_400_000, allDay: false }), true);
  assert.deepEqual([0, 1, 4, 5].map(colourIndex), [1, 2, 1, 2]);
  assert.equal(repeatChoice(null, false), "none");
  assert.equal(repeatChoice({ frequency: "weekly", interval: 1, byDay: ["tu", "mo", "we", "th", "fr"] }, false), "weekdays");
  assert.equal(repeatChoice({ frequency: "weekly", interval: 2, byDay: [] }, false), "custom");
  assert.equal(repeatChoice({ frequency: "monthly", interval: 1, byDay: [] }, false), "monthly");
  assert.deepEqual(repeatFor("weekly", day, null, 4), { frequency: "weekly", interval: 1, byDay: ["mo"], until: null, count: 4 });
  assert.equal(repeatFor("custom", day, null, null), undefined);
  assert.equal(repeatFor("none", day, null, null), null);
});

test("ISO week numbers follow Monday weeks and the first Thursday", () => {
  assert.deepEqual(isoWeek(d(2026, 11, 21)), { week: 47, year: 2026 });
  assert.deepEqual(isoWeek(d(2026, 1, 1)), { week: 1, year: 2026 });
  // 1 January 2027 is a Friday: it still belongs to the last week of 2026.
  assert.deepEqual(isoWeek(d(2027, 1, 1)), { week: 53, year: 2026 });
  // 30 December 2024 is a Monday of the first week of 2025.
  assert.deepEqual(isoWeek(d(2024, 12, 30)), { week: 1, year: 2025 });
  // Weeks change on Monday, also across the March DST change in Europe.
  // (29 March 2026 is the Sunday that ends week 13; DST starts that night.)
  const week = [d(2026, 3, 29), d(2026, 3, 30), d(2026, 3, 31), d(2026, 4, 5)].map((x) => isoWeek(x).week);
  assert.deepEqual(week, [13, 14, 14, 14]);
});

test("Work week and Week open on the coming week at the weekend (ux-02 F23)", async () => {
  const { todayAnchor } = await import("../src/calendar/dates.ts");
  const sat = new Date(2026, 10, 21, 15, 0); // Saturday 21 November 2026
  const sun = new Date(2026, 10, 22, 9, 0);
  const wed = new Date(2026, 10, 18, 9, 0);
  const monday = new Date(2026, 10, 23).getTime();
  assert.equal(todayAnchor("workweek", sat).getTime(), monday);
  assert.equal(todayAnchor("week", sun).getTime(), monday);
  assert.equal(todayAnchor("day", sat).getTime(), new Date(2026, 10, 21).getTime());
  assert.equal(todayAnchor("month", sun).getTime(), new Date(2026, 10, 22).getTime());
  assert.equal(todayAnchor("workweek", wed).getTime(), new Date(2026, 10, 18).getTime());
});

test("the first day of the week can be Sunday or Saturday (card p4-22)", () => {
  const wed = d(2026, 11, 25);
  assert.equal(localText(startOfWeek(wed, 0)), "2026-11-22T00:00:00");
  assert.equal(localText(startOfWeek(wed, 6)), "2026-11-21T00:00:00");
  assert.equal(localText(startOfWeek(d(2026, 11, 22), 0)), "2026-11-22T00:00:00", "a Sunday starts its own week");
  const week = viewDays("week", wed, 0);
  assert.deepEqual([week[0].getDay(), week[6].getDay()], [0, 6]);
  // The work week is Monday to Friday wherever the week starts.
  for (const start of [0, 1, 6]) {
    const work = viewDays("workweek", wed, start);
    assert.deepEqual(work.map((x) => x.getDay()), [1, 2, 3, 4, 5], `start ${start}`);
    assert.equal(work[0].getDate(), 23);
  }
  const month = viewDays("month", wed, 0);
  assert.equal(month[0].getDay(), 0);
  assert.equal(localText(month[0]), "2026-11-01T00:00:00");
  assert.equal(monthWeeks(wed, 6)[0][0].getDay(), 6);
  assert.deepEqual(weekdayOrder(0), [0, 1, 2, 3, 4, 5, 6]);
  assert.deepEqual(weekdayOrder(6), [6, 0, 1, 2, 3, 4, 5]);
  // Week numbers follow the row's Thursday (ISO 8601).
  const row = viewDays("week", d(2027, 1, 3), 0);
  assert.equal(rowWeek(row).week, isoWeek(d(2027, 1, 7)).week);
  // The default follows setWeekStart, for the date pickers.
  setWeekStart(0);
  assert.equal(startOfWeek(wed).getDay(), 0);
  setWeekStart(1);
  assert.equal(startOfWeek(wed).getDay(), 1);
});

test("the first day of the week is stored with the calendar preferences", () => {
  const data = new Map();
  const s = { getItem: (k) => (data.has(k) ? data.get(k) : null), setItem: (k, v) => data.set(k, String(v)) };
  assert.equal(loadCalendarPrefs(() => s).weekStart, 1);
  saveCalendarPrefs(() => s, { ...loadCalendarPrefs(() => s), weekStart: 0 });
  assert.equal(loadCalendarPrefs(() => s).weekStart, 0);
  s.setItem(CAL_KEYS.weekStart, "3");
  assert.equal(loadCalendarPrefs(() => s).weekStart, 1);
});
