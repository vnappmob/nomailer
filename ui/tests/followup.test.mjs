// Unit tests for follow-up flags (card p4-23); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FOLLOW_UP_CHOICES, customTarget, dateContext, dueText, isoDay, parseDay } from "../src/lib/followup.ts";

const at = (y, m, d, h = 10) => new Date(y, m - 1, d, h);

test("due text: today, tomorrow, a weekday within a week, else the date; overdue when passed", () => {
  const now = at(2026, 11, 18); // a Wednesday
  assert.deepEqual(dueText("2026-11-18", now, "en-GB"), { text: "Due today", overdue: false });
  assert.deepEqual(dueText("2026-11-19", now, "en-GB"), { text: "Due tomorrow", overdue: false });
  assert.deepEqual(dueText("2026-11-20", now, "en-GB"), { text: "Due Fri", overdue: false });
  assert.equal(dueText("2026-12-03", now, "en-GB").text, "Due 3 Dec");
  assert.equal(dueText("2027-01-03", now, "en-GB").text, "Due 3 Jan 2027");
  const late = dueText("2026-11-16", now, "en-GB");
  assert.equal(late.overdue, true);
  assert.equal(dueText("nonsense", now).text, "");
});

test("the date context gives today and the offset east of UTC", () => {
  const now = at(2026, 11, 18, 23);
  const c = dateContext(now, false);
  assert.equal(c.today, "2026-11-18");
  assert.equal(c.offsetMinutes, -now.getTimezoneOffset());
  assert.equal(c.reminders, false);
});

test("days are parsed strictly", () => {
  assert.equal(isoDay(parseDay("2026-02-28")), "2026-02-28");
  assert.equal(parseDay("2026-02-30"), null);
  assert.equal(parseDay("26-2-3"), null);
});

test("the menu has the quick choices, Custom, a separator, Mark complete and Clear flag", () => {
  const labels = FOLLOW_UP_CHOICES.map((c) => (c === null ? "-" : c.label));
  assert.deepEqual(labels, ["Today", "Tomorrow", "This week", "Next week", "No date", "Custom…", "-", "Mark complete", "Clear flag"]);
});

test("the custom dialog gives a date and an optional reminder in seconds", () => {
  assert.deepEqual(customTarget("2026-12-01", null), { target: { kind: "custom", due: "2026-12-01", remindAt: null } });
  const r = customTarget("2026-12-01", "2026-11-30T14:30");
  assert.equal(r.target.remindAt, Math.floor(new Date(2026, 10, 30, 14, 30).getTime() / 1000));
  assert.deepEqual(customTarget("", null), { target: { kind: "custom", due: null, remindAt: null } });
  assert.ok("error" in customTarget("2026-13-01", null));
  assert.ok("error" in customTarget("2026-12-01", "tomorrow"));
});
