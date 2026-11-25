import { test } from "node:test";
import assert from "node:assert/strict";

import { directoryPeople, kindLabel, updatedText } from "../src/lib/directory.ts";
import { bookable, initialShowAs, isRoomKind, showAsChoices, splitAttendees } from "../src/calendar/rooms.ts";

const entry = (id, kind, name, email, description = null) => ({ id, kind, name, email, description });
const entries = [
  entry("a", "individual", "Avery Example", "avery@example.test", "Planning"),
  entry("g", "group", "Sales team", "sales@example.test"),
  entry("r", "location", "Room B", "room-b@example.test", "3rd floor, 6 seats"),
  entry("p", "resource", "Projector", "projector@example.test"),
  entry("x", "location", "Old room", null),
];

test("the Directory view lists people and lists, filtered by every word", () => {
  assert.deepEqual(directoryPeople(entries, "").map((e) => e.id), ["a", "g"]);
  assert.deepEqual(directoryPeople(entries, "sales TEAM").map((e) => e.id), ["g"]);
  assert.deepEqual(directoryPeople(entries, "planning").map((e) => e.id), ["a"]);
  assert.deepEqual(directoryPeople(entries, "room").map((e) => e.id), []);
});

test("types and the updated line read in words", () => {
  assert.equal(kindLabel("group"), "Distribution list");
  assert.equal(kindLabel("individual"), "Person");
  assert.equal(kindLabel("location"), "Room");
  assert.equal(updatedText(1000, 1000), "Updated just now.");
  assert.equal(updatedText(0, 60_000), "Updated 1 minute ago.");
  assert.equal(updatedText(0, 5 * 3_600_000), "Updated 5 hours ago.");
});

test("Add room offers rooms and resources with an address, not those booked", () => {
  assert.deepEqual(bookable(entries, "", []).map((e) => e.id), ["r", "p"]);
  assert.deepEqual(bookable(entries, "floor", []).map((e) => e.id), ["r"]);
  assert.deepEqual(bookable(entries, "", [{ email: "ROOM-B@example.test", name: null, kind: "location" }]).map((e) => e.id), ["p"]);
  assert.ok(isRoomKind("resource") && !isRoomKind("individual") && !isRoomKind(undefined));
});

test("the editor's attendees split into people and rooms", () => {
  const { people, rooms } = splitAttendees([
    { email: "bob@example.test", name: "Bob", status: "accepted", role: "required" },
    { email: "room-b@example.test", name: "Room B", status: "declined", role: "required", kind: "location" },
    { email: "c@example.test", name: null, status: "needs-action", role: "optional", kind: "individual" },
  ]);
  assert.deepEqual(people.map((p) => p.email), ["bob@example.test", "c@example.test"]);
  assert.deepEqual(rooms, [{ email: "room-b@example.test", name: "Room B", kind: "location" }]);
});

test("Show as offers Tentative only to the organizer (D44)", () => {
  assert.deepEqual(showAsChoices(true).map((c) => c.label), ["Free", "Tentative", "Busy"]);
  assert.deepEqual(showAsChoices(false).map((c) => c.value), ["free", "busy"]);
  assert.equal(initialShowAs(undefined, true), "busy");
  assert.equal(initialShowAs("tentative", true), "tentative");
  assert.equal(initialShowAs("tentative", false), "busy");
  assert.equal(initialShowAs("free", false), "free");
});
