// Unit tests for the web client's in-page reminders. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  OPT_IN_KEY,
  alertKey,
  notificationOf,
  notifyState,
  readOptIn,
  tabTitle,
  takeFresh,
  writeOptIn,
} from "../src/reminders/inpage.ts";

const MIN = 60_000;
const alert = (over = {}) => ({
  accountId: 1,
  eventId: 7,
  recurrenceId: null,
  alert: "1",
  fireAt: 1_000_000,
  start: 1_000_000 + 15 * MIN,
  end: 1_000_000 + 45 * MIN,
  allDay: false,
  title: "Standup",
  location: "Room 1",
  calendar: "Calendar",
  ...over,
});

test("an alert is announced once while it stays due", () => {
  const seen = new Set();
  const a = alert();
  assert.deepEqual(takeFresh([a], seen), [a]);
  assert.deepEqual(takeFresh([a], seen), []);
  assert.deepEqual(takeFresh([a, alert({ eventId: 8 })], seen).map((r) => r.eventId), [8]);
});

test("an alert that was dismissed or snoozed and comes back is announced again", () => {
  const seen = new Set();
  const a = alert();
  takeFresh([a], seen);
  assert.deepEqual(takeFresh([], seen), []);
  assert.deepEqual(takeFresh([a], seen), [a]);
});

test("a moved event is a new alert", () => {
  const seen = new Set();
  takeFresh([alert()], seen);
  const moved = alert({ fireAt: 2_000_000 });
  assert.notEqual(alertKey(moved), alertKey(alert()));
  assert.deepEqual(takeFresh([moved], seen), [moved]);
});

test("a notification says when the event starts and where", () => {
  const now = 1_000_000;
  assert.deepEqual(notificationOf(alert(), now), {
    title: "Standup",
    body: "Starts in 15 min · Room 1",
    tag: alertKey(alert()),
  });
  assert.equal(notificationOf(alert({ start: now + 20_000 }), now).body, "Starting now · Room 1");
  assert.equal(notificationOf(alert({ start: now - 7 * MIN, location: null }), now).body, "Started 7 min ago · Calendar");
  assert.equal(notificationOf(alert({ allDay: true, location: null, calendar: null }), now).body, "All day");
  assert.equal(notificationOf(alert({ title: "" }), now).title, "(No title)");
});

test("the tab title shows the number of alerts that are due", () => {
  assert.equal(tabTitle("NoMailer", 0), "NoMailer");
  assert.equal(tabTitle("NoMailer", 3), "(3) NoMailer");
});

test("notifications need both the user's choice and the browser's permission", () => {
  assert.equal(notifyState(null, true), "unsupported");
  assert.equal(notifyState("denied", true), "blocked");
  assert.equal(notifyState("default", true), "off");
  assert.equal(notifyState("granted", false), "off");
  assert.equal(notifyState("granted", true), "on");
});

test("the opt-in is kept in storage and survives a storage that fails", () => {
  const data = new Map();
  const storage = {
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => data.set(k, v),
    removeItem: (k) => data.delete(k),
  };
  assert.equal(readOptIn(storage), false);
  writeOptIn(storage, true);
  assert.equal(data.get(OPT_IN_KEY), "1");
  assert.equal(readOptIn(storage), true);
  writeOptIn(storage, false);
  assert.equal(readOptIn(storage), false);
  const broken = {
    getItem: () => {
      throw new Error("blocked");
    },
    setItem: () => {
      throw new Error("blocked");
    },
    removeItem: () => {
      throw new Error("blocked");
    },
  };
  assert.equal(readOptIn(broken), false);
  assert.doesNotThrow(() => writeOptIn(broken, true));
  assert.equal(readOptIn(undefined), false);
});
