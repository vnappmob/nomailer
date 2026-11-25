import assert from "node:assert/strict";
import test from "node:test";
import {
  customTimeProblem,
  describeWhen,
  isScheduled,
  sendPresets,
  undoReleaseTime,
} from "../src/lib/sendLater.ts";

const local = (y, m, d, h = 0, min = 0) => new Date(y, m - 1, d, h, min);

test("the presets are tomorrow morning and afternoon, and the next Monday", () => {
  // Thursday 26 November 2026
  const presets = sendPresets(local(2026, 11, 26, 15, 40));
  assert.deepEqual(
    presets.map((p) => [p.id, new Date(p.at).getDate(), new Date(p.at).getHours()]),
    [
      ["tomorrow-morning", 27, 8],
      ["tomorrow-afternoon", 27, 13],
      ["monday-morning", 30, 8],
    ],
  );
});

test("Monday morning is left out when tomorrow is Monday, and found from a Monday", () => {
  // Sunday 22 November 2026: tomorrow is Monday.
  assert.deepEqual(sendPresets(local(2026, 11, 22, 9)).map((p) => p.id), ["tomorrow-morning", "tomorrow-afternoon"]);
  // Monday 23 November: the next Monday is a week away.
  const monday = sendPresets(local(2026, 11, 23, 9)).find((p) => p.id === "monday-morning");
  assert.equal(new Date(monday.at).getDate(), 30);
  // Saturday 28 November: tomorrow is Sunday, Monday is the day after.
  const sat = sendPresets(local(2026, 11, 28, 9)).find((p) => p.id === "monday-morning");
  assert.equal(new Date(sat.at).getDate(), 30);
});

test("presets beyond what the server holds are left out", () => {
  const now = local(2026, 11, 26, 15, 40);
  const hours = 24 * 3600;
  assert.deepEqual(sendPresets(now, hours).map((p) => p.id), ["tomorrow-morning", "tomorrow-afternoon"]);
  assert.deepEqual(sendPresets(now, 3600), []);
});

test("a custom time must be ahead and within the server's limit", () => {
  const now = local(2026, 11, 26, 15, 40);
  assert.equal(customTimeProblem(null, now, null), "Choose a date and a time.");
  assert.match(customTimeProblem(now.getTime() + 30_000, now, null), /at least a minute/);
  assert.equal(customTimeProblem(now.getTime() + 3600_000, now, null), null);
  const week = 7 * 86_400;
  assert.equal(customTimeProblem(now.getTime() + 3 * 86_400_000, now, week), null);
  assert.match(customTimeProblem(now.getTime() + 9 * 86_400_000, now, week), /up to 7 days/);
  assert.match(customTimeProblem(now.getTime() + 7200_000, now, 3600), /cannot hold/);
});

test("a release time is described by its day", () => {
  const now = local(2026, 11, 26, 15, 40);
  const secs = (d) => d.getTime() / 1000;
  assert.match(describeWhen(secs(local(2026, 11, 26, 18, 5)), now), /^today /);
  assert.match(describeWhen(secs(local(2026, 11, 27, 8, 0)), now), /^tomorrow /);
  assert.doesNotMatch(describeWhen(secs(local(2026, 11, 30, 8, 0)), now), /^(today|tomorrow)/);
});

test("undo send gives a release time only when it is on", () => {
  assert.equal(undoReleaseTime(0, 5_000_000), null);
  assert.equal(undoReleaseTime(10, 5_000_999), 5010);
});

test("an entry is scheduled while its time is ahead or the server holds it", () => {
  const now = 1_000_000_000;
  assert.equal(isScheduled({ sending: true, sendAt: now / 1000 + 5, held: false }, now), true);
  assert.equal(isScheduled({ sending: true, sendAt: now / 1000 - 5, held: false }, now), false);
  assert.equal(isScheduled({ sending: true, sendAt: now / 1000 - 5, held: true }, now), true);
  assert.equal(isScheduled({ sending: true, sendAt: null, held: false }, now), false);
  assert.equal(isScheduled({ sending: false, sendAt: now / 1000 + 5, held: false }, now), false);
});
