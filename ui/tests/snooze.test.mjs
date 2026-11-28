// Unit tests for snooze (card ux-56); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { choiceHint, customSnooze, snoozeChoices, snoozedText } from "../src/lib/snooze.ts";

const at = (y, m, d, h = 10, min = 0) => new Date(y, m - 1, d, h, min);
const local = (seconds) => {
  const d = new Date(seconds * 1000);
  return [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes()];
};

test("snooze choices on a weekday morning", () => {
  const list = snoozeChoices(at(2026, 11, 18, 10, 20)); // a Wednesday
  assert.deepEqual(
    list.map((c) => c.label),
    ["Later today", "Tomorrow", "This weekend", "Next week", "Choose a date…"],
  );
  assert.deepEqual(local(list[0].at), [2026, 11, 18, 14, 0]);
  assert.deepEqual(local(list[1].at), [2026, 11, 19, 8, 0]);
  assert.deepEqual(local(list[2].at), [2026, 11, 21, 9, 0]);
  assert.deepEqual(local(list[3].at), [2026, 11, 23, 8, 0]);
  assert.equal(list[4].at, null);
});

test("later today is left out in the evening; this weekend on Saturday and Sunday", () => {
  const evening = snoozeChoices(at(2026, 11, 18, 19));
  assert.equal(evening[0].label, "Tomorrow");
  const saturday = snoozeChoices(at(2026, 11, 21, 9));
  assert.deepEqual(
    saturday.map((c) => c.label),
    ["Later today", "Tomorrow", "Next week", "Choose a date…"],
  );
  assert.deepEqual(local(saturday[2].at), [2026, 11, 23, 8, 0]);
  const sunday = snoozeChoices(at(2026, 11, 22, 20));
  assert.deepEqual(local(sunday.find((c) => c.label === "Next week").at), [2026, 11, 23, 8, 0]);
  // An exact hour moves three hours.
  assert.deepEqual(local(snoozeChoices(at(2026, 11, 18, 9))[0].at), [2026, 11, 18, 12, 0]);
});

test("a chosen date must be a valid time in the future", () => {
  const now = at(2026, 11, 18, 10);
  assert.deepEqual(local(customSnooze("2026-11-20T07:30", now).at), [2026, 11, 20, 7, 30]);
  assert.ok("error" in customSnooze("2026-11-17T07:30", now));
  assert.ok("error" in customSnooze("2026-02-30T07:30", now));
  assert.ok("error" in customSnooze("", now));
});

test("the row and menu texts", () => {
  const now = at(2026, 11, 18, 10);
  const s = (d) => Math.floor(d.getTime() / 1000);
  assert.equal(snoozedText(s(at(2026, 11, 18, 15)), now, "en-GB"), "Until 15:00");
  assert.equal(snoozedText(s(at(2026, 11, 20, 8)), now, "en-GB"), "Until Fri 08:00");
  assert.equal(snoozedText(s(at(2026, 12, 3, 8)), now, "en-GB"), "Until 3 Dec");
  assert.equal(snoozedText(s(at(2026, 11, 18, 9)), now, "en-GB"), "Due now");
  assert.equal(choiceHint(s(at(2026, 11, 18, 15)), now, "en-GB"), "15:00");
  assert.equal(choiceHint(s(at(2026, 11, 19, 8)), now, "en-GB"), "Thu 08:00");
});
