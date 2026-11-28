// Unit tests for accounts without mail and calendar subscriptions (card
// l-01, D59). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { calendarOnly, eventsText, hasMail, mailAccounts, nearestColour, refreshText } from "../src/lib/subscriptions.ts";

const mail = { id: 1, name: "Work", mail: true, calendar: true, contacts: true };
const older = { id: 2, name: "Older shell" };
const sub = { id: 3, name: "Holidays", mail: false, calendar: true, contacts: false };

test("accounts without mail are left out of the mail lists", () => {
  assert.equal(hasMail(mail), true);
  assert.equal(hasMail(older), true);
  assert.equal(hasMail(sub), false);
  assert.deepEqual(
    mailAccounts([mail, sub, older]).map((a) => a.id),
    [1, 2],
  );
});

test("an account with calendars only reads as a subscription", () => {
  assert.equal(calendarOnly(sub), true);
  assert.equal(calendarOnly(mail), false);
  assert.equal(calendarOnly(older), false);
  assert.equal(calendarOnly({ mail: false, contacts: true }), false);
});

test("a calendar's own colour proposes the nearest palette colour", () => {
  assert.equal(nearestColour("#40e0d0"), 1); // turquoise: teal
  assert.equal(nearestColour("#0f766e"), 1);
  assert.equal(nearestColour("#4f5bd5"), 2);
  assert.equal(nearestColour("#ff8c00"), 3); // dark orange: amber
  assert.equal(nearestColour("#ff1493"), 4); // deep pink: rose
  assert.equal(nearestColour("#808080"), 8); // grey
  assert.equal(nearestColour(null), null);
  assert.equal(nearestColour("not a colour"), null);
});

test("refresh intervals and counts read as sentences", () => {
  assert.equal(refreshText(60), "Every hour");
  assert.equal(refreshText(240), "Every 4 hours");
  assert.equal(refreshText(15), "Every 15 minutes");
  assert.equal(refreshText(1440), "Every day");
  assert.equal(refreshText(90), "Every 90 minutes");
  assert.equal(eventsText(0), "No events");
  assert.equal(eventsText(1), "1 event");
  assert.equal(eventsText(20000), "20,000 events");
});
