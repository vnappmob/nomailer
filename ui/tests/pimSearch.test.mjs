// Unit tests for the shared search helpers; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { anyHits, eventDetail, hitWhen, moreNote, noPimResults } from "../src/lib/pimSearch.ts";

const hit = (over = {}) => ({
  eventId: 1,
  recurrenceId: null,
  start: Date.UTC(2027, 2, 1, 9, 0),
  end: Date.UTC(2027, 2, 1, 10, 0),
  allDay: false,
  title: "Planning",
  location: null,
  calendarIds: [1],
  outsideWindow: false,
  ...over,
});

test("nothing found is told apart from something found", () => {
  assert.equal(anyHits(noPimResults), false);
  assert.equal(anyHits({ ...noPimResults, contactTotal: 1 }), true);
  assert.equal(anyHits({ ...noPimResults, eventTotal: 2 }), true);
});

test("the note counts what is not shown", () => {
  assert.equal(moreNote(8, 8, "event"), null);
  assert.equal(moreNote(8, 9, "event"), "and 1 more event");
  assert.equal(moreNote(8, 20, "contact"), "and 12 more contacts");
});

test("an all-day event has no time", () => {
  assert.match(hitWhen(hit({ allDay: true }), "en-GB"), /, all day$/);
  assert.doesNotMatch(hitWhen(hit(), "en-GB"), /all day/);
});

test("an event far from now says so instead of showing a date", () => {
  assert.equal(hitWhen(hit({ outsideWindow: true }), "en-GB"), "Repeats outside the nearby years");
});

test("the location follows the time", () => {
  assert.ok(eventDetail(hit({ location: "Room Alpha" }), "en-GB").endsWith(" · Room Alpha"));
  assert.ok(!eventDetail(hit(), "en-GB").includes("·"));
});
