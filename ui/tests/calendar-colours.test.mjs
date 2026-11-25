// Unit tests for calendar colours and calendar preferences. Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  FILL_PERCENT,
  SWATCHES,
  TEXT_PERCENT,
  colourStyle,
  contrast,
  mix,
  normaliseHex,
  tokenOf,
} from "../src/calendar/colours.ts";
import {
  DEFAULTS,
  DEFAULT_WORK_HOURS,
  KEYS,
  isCalendarPrefKey,
  loadCalendarPrefs,
  saveCalendarPrefs,
} from "../src/calendar/prefs.ts";

function memory(initial = {}) {
  const data = new Map(Object.entries(initial));
  return { getItem: (k) => (data.has(k) ? data.get(k) : null), setItem: (k, v) => data.set(k, String(v)) };
}

test("a stored colour is a swatch, a free colour, or invalid", () => {
  assert.equal(normaliseHex(" #0F766E "), "#0f766e");
  assert.equal(normaliseHex("teal"), null);
  assert.equal(normaliseHex("#fff"), null);
  assert.equal(tokenOf("#6D28D9"), 5);
  assert.equal(tokenOf("#123456"), null);
  assert.equal(SWATCHES.length, 8);
});

test("a swatch uses the theme tokens, a calendar without colour its position, a free colour a mix", () => {
  assert.match(colourStyle("#4f5bd5", 1), /--c: var\(--cal-2\)/);
  assert.match(colourStyle(null, 2), /var\(--cal-2\)/);
  assert.match(colourStyle("not a colour", 1), /var\(--cal-1\)/);
  const free = colourStyle("#123456", 1);
  assert.match(free, /--c: #123456;/);
  assert.match(free, new RegExp(`color-mix\\(in srgb, #123456 ${FILL_PERCENT}%, var\\(--surface\\)\\)`));
  assert.match(free, new RegExp(`color-mix\\(in srgb, #123456 ${TEXT_PERCENT}%, var\\(--text\\)\\)`));
});

test("the text of a free colour stays readable on its fill, in both themes, for any hue", () => {
  const themes = [
    { surface: "#ffffff", text: "#13201e" },
    { surface: "#141d1c", text: "#e5eeec" },
  ];
  const colours = ["#ffffff", "#000000", "#ffff00", "#00ffff", "#ff00ff", "#ff0000", "#00ff00", "#0000ff", "#808080"];
  for (let h = 0; h < 360; h += 15) {
    const c = (n) => Math.round(255 * (0.5 + 0.5 * Math.cos(((h + n) * Math.PI) / 180)));
    colours.push(`#${[c(0), c(120), c(240)].map((v) => v.toString(16).padStart(2, "0")).join("")}`);
  }
  for (const t of themes) {
    for (const hex of colours) {
      const fill = mix(hex, FILL_PERCENT, t.surface);
      const text = mix(hex, TEXT_PERCENT, t.text);
      assert.ok(contrast(fill, text) >= 4.5, `${hex} on ${t.surface}: ${contrast(fill, text).toFixed(2)}`);
    }
  }
});

test("calendar preferences default to 08:00-17:00 Monday to Friday and no week numbers", () => {
  assert.deepEqual(loadCalendarPrefs(() => memory()), DEFAULTS);
  assert.deepEqual(DEFAULT_WORK_HOURS.days, [1, 2, 3, 4, 5]);
});

test("stored work hours and week numbers are read back; bad values fall back", () => {
  const s = memory();
  saveCalendarPrefs(() => s, { workHours: { start: 9 * 60, end: 18 * 60 + 30, days: [0, 1, 2] }, weekNumbers: true, weekStart: 0 });
  assert.deepEqual(loadCalendarPrefs(() => s), {
    workHours: { start: 540, end: 1110, days: [0, 1, 2] },
    weekNumbers: true,
    weekStart: 0,
  });
  const bad = memory({ [KEYS.workStart]: "abc", [KEYS.workEnd]: "99999", [KEYS.workDays]: "1,9", [KEYS.weekNumbers]: "yes" });
  assert.deepEqual(loadCalendarPrefs(() => bad), DEFAULTS);
  // An end before the start would shade the whole day.
  const backwards = memory({ [KEYS.workStart]: "1020", [KEYS.workEnd]: "480" });
  assert.deepEqual(loadCalendarPrefs(() => backwards).workHours, DEFAULT_WORK_HOURS);
  // No working day at all is allowed: the whole week is shaded.
  assert.deepEqual(loadCalendarPrefs(() => memory({ [KEYS.workDays]: "" })).workHours.days, []);
});

test("a storage that throws gives the defaults and saving does not throw", () => {
  const broken = () => {
    throw new Error("blocked");
  };
  assert.deepEqual(loadCalendarPrefs(broken), DEFAULTS);
  assert.doesNotThrow(() => saveCalendarPrefs(broken, DEFAULTS));
});

test("only the calendar keys count as calendar preference changes", () => {
  assert.equal(isCalendarPrefKey("calendarWorkStart"), true);
  assert.equal(isCalendarPrefKey("theme"), false);
  assert.equal(isCalendarPrefKey(null), true);
});
