// Unit tests for reading and showing dates and times in the date and time
// fields. Run with `npm --prefix ui test`. Locales are named, so results do
// not depend on the test machine's own.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  dateExample,
  dateOf,
  formatDate,
  formatTime,
  nearestSuggestion,
  numericOrder,
  parseDate,
  parseTime,
  shiftDate,
  timeSuggestions,
  uses12Hour,
} from "../src/lib/dateInput.ts";

const today = new Date(2026, 10, 22, 9, 15);
const gb = { locale: "en-GB", today };
const us = { locale: "en-US", today };

test("values are checked as calendar dates", () => {
  assert.equal(dateOf("2026-11-30")?.getDate(), 30);
  assert.equal(dateOf("2026-02-29"), null);
  assert.equal(dateOf("2028-02-29")?.getMonth(), 1);
  assert.equal(dateOf("30/11/2026"), null);
  assert.equal(dateOf(""), null);
});

test("dates are shown in the locale's words", () => {
  // ICU versions differ on the comma after the weekday in British English.
  assert.match(formatDate("2026-11-30", "en-GB"), /^Mon,? 30 Nov 2026$/u);
  assert.equal(formatDate("2026-11-30", "en-US"), "Mon, Nov 30, 2026");
  assert.equal(formatDate("nonsense", "en-GB"), "");
});

test("the numeric order and the example follow the locale", () => {
  assert.deepEqual(numericOrder("en-GB"), ["d", "m", "y"]);
  assert.deepEqual(numericOrder("en-US"), ["m", "d", "y"]);
  assert.deepEqual(numericOrder("sv-SE"), ["y", "m", "d"]);
  assert.equal(dateExample("en-GB"), "30/11/2026");
  assert.equal(dateExample("en-US"), "11/30/2026");
});

test("numeric dates are read in the locale's order", () => {
  assert.equal(parseDate("30/11/2026", gb), "2026-11-30");
  assert.equal(parseDate("30.11.2026", gb), "2026-11-30");
  assert.equal(parseDate("30-11-26", gb), "2026-11-30");
  assert.equal(parseDate("3 12 2026", gb), "2026-12-03");
  assert.equal(parseDate("11/30/2026", us), "2026-11-30");
  assert.equal(parseDate("30/11/2026", us), null);
  assert.equal(parseDate("30112026", gb), "2026-11-30");
  assert.equal(parseDate("301126", gb), "2026-11-30");
});

test("ISO dates are read in every locale", () => {
  assert.equal(parseDate("2026-11-30", gb), "2026-11-30");
  assert.equal(parseDate("2026-11-30", us), "2026-11-30");
  assert.equal(parseDate("2026/11/30", us), "2026-11-30");
});

test("a date without a year takes the year of the current value", () => {
  assert.equal(parseDate("30/11", gb), "2026-11-30");
  assert.equal(parseDate("5/1", { ...gb, base: "2027-03-01" }), "2027-01-05");
  assert.equal(parseDate("1/5", { ...us, base: "2027-03-01" }), "2027-01-05");
});

test("month names are read in the locale and in English", () => {
  assert.equal(parseDate("30 Nov", gb), "2026-11-30");
  assert.equal(parseDate("Nov 30", us), "2026-11-30");
  assert.equal(parseDate("30 November 2027", gb), "2027-11-30");
  assert.equal(parseDate("December 1, 2026", us), "2026-12-01");
  assert.equal(parseDate("1st dec", gb), "2026-12-01");
  assert.equal(parseDate("30 nov.", gb), "2026-11-30");
  assert.equal(parseDate("30 novembre 2026", { locale: "fr-FR", today }), "2026-11-30");
  assert.equal(parseDate("30 Nov 2026", { locale: "fr-FR", today }), "2026-11-30");
});

test("the displayed text is read back", () => {
  for (const locale of ["en-GB", "en-US", "en-AU", "fr-FR", "de-DE"]) {
    const shown = formatDate("2026-11-30", locale);
    assert.equal(parseDate(shown, { locale, today }), "2026-11-30", `${locale}: ${shown}`);
  }
});

test("relative words count from today", () => {
  assert.equal(parseDate("today", gb), "2026-11-22");
  assert.equal(parseDate("Tomorrow", gb), "2026-11-23");
  assert.equal(parseDate("yesterday", gb), "2026-11-21");
});

test("text that is not a date is refused", () => {
  for (const text of ["", "  ", "31/11/2026", "32/1", "13/13/2026", "hello", "30 Nov Dec", "1/2/3/4", "123"]) {
    assert.equal(parseDate(text, gb), null, text);
  }
});

test("times are shown on the locale's clock", () => {
  assert.equal(uses12Hour("en-GB"), false);
  assert.equal(uses12Hour("en-US"), true);
  assert.equal(formatTime("08:30", "en-GB"), "08:30");
  assert.equal(formatTime("20:05", "en-GB"), "20:05");
  assert.match(formatTime("08:30", "en-US"), /^8:30\s?AM$/u);
  assert.match(formatTime("20:05", "en-US"), /^8:05\s?PM$/u);
  assert.equal(formatTime("8:30", "en-GB"), "");
});

test("typed times are read in the common forms", () => {
  const cases = {
    8: "08:00",
    "08": "08:00",
    830: "08:30",
    "0830": "08:30",
    2030: "20:30",
    "8:30": "08:30",
    "8.30": "08:30",
    "20h30": "20:30",
    "20h": null,
    "8:30 pm": "20:30",
    "8:30PM": "20:30",
    "8pm": "20:00",
    "8p": "20:00",
    "12am": "00:00",
    "12 pm": "12:00",
    "12:15 a.m.": "00:15",
    "8:30 AM": "08:30",
    "23:59": "23:59",
  };
  for (const [text, want] of Object.entries(cases)) assert.equal(parseTime(text), want, text);
  for (const text of ["", "24:00", "8:60", "13pm", "0am", "abc", "8:3", "12345"]) {
    assert.equal(parseTime(text), null, text);
  }
});

test("the shown 12-hour time is read back", () => {
  for (const v of ["00:00", "08:30", "12:00", "12:45", "20:05"]) {
    assert.equal(parseTime(formatTime(v, "en-US")), v);
    assert.equal(parseTime(formatTime(v, "en-GB")), v);
  }
});

test("time suggestions are every 15 minutes, and the current one is found", () => {
  const s = timeSuggestions();
  assert.equal(s.length, 96);
  assert.equal(s[0], "00:00");
  assert.equal(s[1], "00:15");
  assert.equal(s[95], "23:45");
  assert.equal(nearestSuggestion("08:30", s), 34);
  assert.equal(nearestSuggestion("08:40", s), 34);
  assert.equal(nearestSuggestion("", s), 0);
});

test("dates move by days across months and years", () => {
  assert.equal(shiftDate("2026-11-30", 1), "2026-12-01");
  assert.equal(shiftDate("2026-01-01", -1), "2025-12-31");
  assert.equal(shiftDate("bad", 1), "bad");
});
