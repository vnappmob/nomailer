// Unit tests for the data of a calendar print (card p4-20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { calendarPrintData, dayItems } from "../src/calendar/printData.ts";
import { viewDays } from "../src/calendar/dates.ts";

const at = (y, m, d, h = 0, min = 0) => new Date(y, m - 1, d, h, min).getTime();
const occ = (start, end, title, extra = {}) => ({ start, end, allDay: false, title, location: null, colour: null, ...extra });

test("a day lists all-day items first, then the others by start", () => {
  const day = new Date(2026, 10, 23);
  const items = dayItems(
    [
      occ(at(2026, 11, 23, 14), at(2026, 11, 23, 15), "Late"),
      occ(at(2026, 11, 23, 9), at(2026, 11, 23, 10), "Early", { location: " Room 4 " }),
      occ(at(2026, 11, 23), at(2026, 11, 24), "Holiday", { allDay: true }),
      occ(at(2026, 11, 24, 9), at(2026, 11, 24, 10), "Tomorrow"),
    ],
    day,
  );
  assert.deepEqual(items.map((i) => i.title), ["Holiday", "Early", "Late"]);
  assert.equal(items[0].time, "All day");
  assert.equal(items[1].location, "Room 4");
  assert.ok(items[1].time.includes("–"));
});

test("an untitled event is named", () => {
  const items = dayItems([occ(at(2026, 11, 23, 9), at(2026, 11, 23, 10), "  ")], new Date(2026, 10, 23));
  assert.equal(items[0].title, "(no title)");
});

test("a week print has a column per day and keeps the view's heading", () => {
  const anchor = new Date(2026, 10, 25);
  const days = viewDays("week", anchor);
  const data = calendarPrintData("week", anchor, days, [occ(at(2026, 11, 25, 9), at(2026, 11, 25, 10), "Stand-up")], "23 – 29 November 2026");
  assert.equal(data.kind, "week");
  assert.equal(data.weekdays.length, 7);
  assert.equal(data.days.length, 7);
  assert.equal(data.title, "23 – 29 November 2026");
  assert.equal(data.days.filter((d) => d.items.length > 0).length, 1);
});

test("a work week has five columns", () => {
  const anchor = new Date(2026, 10, 25);
  const data = calendarPrintData("workweek", anchor, viewDays("workweek", anchor), [], "x");
  assert.equal(data.weekdays.length, 5);
  assert.equal(data.days.length, 5);
});

test("a month print greys the days around the month", () => {
  const anchor = new Date(2026, 10, 15);
  const days = viewDays("month", anchor);
  const data = calendarPrintData("month", anchor, days, [], "November 2026");
  assert.equal(data.kind, "month");
  assert.equal(data.days.length % 7, 0);
  assert.equal(data.days.filter((d) => d.inRange).length, 30);
  assert.ok(data.days.some((d) => !d.inRange));
});

test("a day print has no weekday headings", () => {
  const anchor = new Date(2026, 10, 23);
  const data = calendarPrintData("day", anchor, viewDays("day", anchor), [], "Monday");
  assert.equal(data.kind, "day");
  assert.deepEqual(data.weekdays, []);
});
