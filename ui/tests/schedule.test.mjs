// Unit tests for the scheduling assistant. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  FIRST_HOUR,
  LAST_HOUR,
  blocks,
  conflicts,
  instantOf,
  localIn,
  mergeBusy,
  place,
  slotAt,
  zoneOffset,
} from "../src/calendar/schedule.ts";

const H = 3_600_000;
const DAY = Date.UTC(2027, 2, 12); // a day start, as an instant

test("instants on an event's own clock", () => {
  // 14:00 in Paris in November is 13:00 UTC; in July it is 12:00 UTC.
  assert.equal(instantOf("2027-11-26T14:00:00", "Europe/Paris"), Date.UTC(2027, 10, 26, 13));
  assert.equal(instantOf("2027-07-01T14:00:00", "Europe/Paris"), Date.UTC(2027, 6, 1, 12));
  assert.equal(zoneOffset("Asia/Ho_Chi_Minh", Date.UTC(2027, 0, 1)), 7 * H);
  assert.equal(localIn(Date.UTC(2027, 10, 26, 13), "Europe/Paris"), "2027-11-26T14:00:00");
  assert.equal(localIn(instantOf("2027-03-08T09:30:00", "America/New_York"), "America/New_York"), "2027-03-08T09:30:00");
  // Without a zone, the viewer's clock.
  const t = instantOf("2027-03-08T09:30:00", null);
  assert.equal(localIn(t, null), "2027-03-08T09:30:00");
});

test("busy periods are placed on the shown hours", () => {
  const span = (LAST_HOUR - FIRST_HOUR) * H;
  assert.deepEqual(place(DAY + 9 * H, DAY + 10 * H, DAY), {
    left: (2 * H) / span,
    width: H / span,
  });
  // Clipped at the edges, and left out when outside.
  assert.equal(place(DAY + 5 * H, DAY + 8 * H, DAY).left, 0);
  assert.equal(place(DAY, DAY + 6 * H, DAY), null);
  assert.equal(place(DAY + 20 * H, DAY + 21 * H, DAY), null);
  const b = blocks([{ start: DAY + 9 * H, end: DAY + 10 * H, status: "tentative" }], DAY);
  assert.equal(b.length, 1);
  assert.equal(b[0].status, "tentative");
});

test("the all-attendees row merges rows and keeps the strongest status", () => {
  const merged = mergeBusy([
    [{ start: 9, end: 11, status: "tentative" }],
    [
      { start: 10, end: 12, status: "confirmed" },
      { start: 12, end: 13, status: "confirmed" },
    ],
    [{ start: 15, end: 16, status: "unavailable" }],
  ]);
  assert.deepEqual(merged, [
    { start: 9, end: 10, status: "tentative" },
    { start: 10, end: 13, status: "confirmed" },
    { start: 15, end: 16, status: "unavailable" },
  ]);
  assert.deepEqual(mergeBusy([[], []]), []);
});

test("conflicts ignore tentative time", () => {
  const busy = [
    { start: 10, end: 20, status: "tentative" },
    { start: 30, end: 40, status: "confirmed" },
  ];
  assert.equal(conflicts(busy, 12, 18), false);
  assert.equal(conflicts(busy, 35, 50), true);
  assert.equal(conflicts(busy, 40, 50), false);
});

test("a click picks the half hour it falls in", () => {
  assert.equal(slotAt(0, DAY), DAY + FIRST_HOUR * H);
  const span = LAST_HOUR - FIRST_HOUR;
  assert.equal(slotAt((2.7) / span, DAY), DAY + (FIRST_HOUR + 2.5) * H);
  assert.equal(slotAt(2, DAY), DAY + LAST_HOUR * H);
});
