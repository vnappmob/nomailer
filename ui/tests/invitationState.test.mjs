// Unit tests for the states of the invitation card when a message updates or
// cancels a meeting already in the calendar (card ux-84). Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  appliedLine,
  cancelHint,
  cardLabel,
  cardState,
  changeRows,
  olderHint,
  pillOf,
  removeLabel,
  shortWhen,
  tagOf,
  updateHint,
} from "../src/lib/invitationState.ts";

const fmt = { locale: "en-GB", timeZone: "Europe/Paris" };
// Thu 26 Nov 2026 14:00–15:00 and Fri 27 Nov 2026 15:00–16:00 in Paris.
const thu = { start: Date.UTC(2026, 10, 26, 13), end: Date.UTC(2026, 10, 26, 14) };
const fri = { start: Date.UTC(2026, 10, 27, 14), end: Date.UTC(2026, 10, 27, 15) };

const invitation = (extra = {}) => ({
  method: "REQUEST",
  title: "Design review",
  ...fri,
  allDay: false,
  recurring: false,
  location: "Meeting room 3, 5th floor",
  organizer: "organizer@example.test",
  attendees: 4,
  canRespond: true,
  eventId: 7,
  myStatus: "accepted",
  freshness: "newer",
  changes: ["when", "where"],
  previous: {
    ...thu,
    allDay: false,
    recurring: false,
    location: "Meeting room 2, 4th floor",
    title: "Design review",
    firstRecurrenceId: null,
  },
  recurrenceId: null,
  sequence: 2,
  ...extra,
});

test("the card state follows the comparison with the stored event", () => {
  assert.equal(cardState(invitation()), "update");
  assert.equal(cardState(invitation({ freshness: "same" })), "invitation");
  assert.equal(cardState(invitation({ freshness: "older" })), "older");
  // Not stored, or a shell without the comparison: as before.
  assert.equal(cardState(invitation({ eventId: null, freshness: null })), "invitation");
  assert.equal(cardState(invitation({ freshness: undefined })), "invitation");
  assert.equal(cardState(invitation({ method: "CANCEL" })), "cancelled");
  assert.equal(cardState(invitation({ method: "CANCEL", freshness: "same" })), "cancelled");
  assert.equal(cardState(invitation({ method: "CANCEL", freshness: "older" })), "older");
  assert.equal(cardState(invitation({ method: "CANCEL", eventId: null, freshness: null })), "cancelled-absent");
  assert.equal(cardState(invitation({ method: "CANCEL", freshness: null })), "cancelled-locked");
  assert.equal(cardState(invitation({ method: "REPLY" })), "other");
});

test("each state is named in words, not only by colour", () => {
  assert.equal(cardLabel("update"), "Meeting update, not in your calendar yet");
  assert.equal(cardLabel("cancelled"), "Meeting cancellation");
  assert.equal(cardLabel("invitation"), "Meeting invitation");
  assert.equal(tagOf(invitation(), "update"), "Updated");
  assert.equal(tagOf(invitation({ freshness: "same" }), "invitation"), "Updated");
  assert.equal(tagOf(invitation({ sequence: 0, freshness: "same" }), "invitation"), null);
  assert.equal(tagOf(invitation({ method: "CANCEL" }), "cancelled"), "Cancelled");
  assert.deepEqual(pillOf(invitation(), "update"), {
    text: "Updated by organizer@example.test · not in your calendar yet",
    tone: "warn",
  });
  assert.deepEqual(pillOf(invitation({ freshness: "same" }), "invitation"), {
    text: "In your calendar · Accepted",
    tone: "ok",
  });
  assert.equal(pillOf(invitation({ freshness: "older" }), "older").text, "This update is older than the one in your calendar");
  assert.equal(pillOf(invitation({ freshness: "older" }), "older").tone, "neutral");
  assert.equal(
    pillOf(invitation({ method: "CANCEL", freshness: "older" }), "older").text,
    "This cancellation is older than the one in your calendar",
  );
  assert.deepEqual(pillOf(invitation({ method: "CANCEL" }), "cancelled"), {
    text: "Cancelled by organizer@example.test · still in your calendar",
    tone: "err",
  });
  assert.equal(pillOf(invitation({ method: "CANCEL", eventId: null }), "cancelled-absent"), null);
});

test("what changed lists old and new values in the card's order", () => {
  assert.equal(shortWhen(fri.start, fri.end, false, fmt), "Fri 27 Nov · 15:00–16:00");
  assert.equal(shortWhen(fri.start, fri.end, true, fmt), "Fri 27 Nov · all day");
  assert.deepEqual(changeRows(invitation(), fmt), [
    {
      label: "When",
      old: "Thu 26 Nov · 14:00–15:00",
      new: "Fri 27 Nov · 15:00–16:00",
      spoken: "When: changed from Thu 26 Nov · 14:00–15:00 to Fri 27 Nov · 15:00–16:00",
    },
    {
      label: "Where",
      old: "Meeting room 2, 4th floor",
      new: "Meeting room 3, 5th floor",
      spoken: "Where: changed from Meeting room 2, 4th floor to Meeting room 3, 5th floor",
    },
  ]);
  const others = changeRows(
    invitation({ changes: ["title", "repeats", "description"], title: "Review", recurring: true }),
    fmt,
  );
  assert.deepEqual(
    others.map((r) => [r.label, r.old, r.new]),
    [
      ["Title", "Design review", "Review"],
      ["Repeats", "Does not repeat", "Repeats"],
      ["Description", null, "Description changed"],
    ],
  );
  const both = invitation({ changes: ["repeats"], recurring: true });
  both.previous.recurring = true;
  assert.deepEqual(changeRows(both, fmt).map((r) => [r.old, r.new]), [[null, "The repeat pattern changed"]]);
  assert.deepEqual(changeRows(invitation({ previous: null })), []);
});

test("the hints say what is sent and what the calendar holds", () => {
  assert.equal(
    updateHint(invitation()),
    "Your answer: Accepted. Update calendar keeps it and sends nothing to organizer@example.test. Choose another answer to change it; organizer@example.test is told.",
  );
  assert.match(updateHint(invitation({ changes: [] })), /^organizer@example.test sent an update with no visible changes\. /);
  assert.equal(
    updateHint(invitation({ myStatus: "needs-action" })),
    "Update calendar keeps it unanswered and sends nothing to organizer@example.test.",
  );
  assert.equal(
    appliedLine(invitation(), new Date(Date.UTC(2026, 11, 4, 9, 12)), fmt),
    "Calendar updated to this version at 10:12. Nothing was sent to organizer@example.test.",
  );
  assert.equal(
    olderHint(invitation({ freshness: "older" }), fmt),
    "Your calendar has a later version: Thu 26 Nov · 14:00–15:00, Meeting room 2, 4th floor. You answered Accepted.",
  );
  assert.equal(olderHint(invitation({ previous: null, myStatus: null })), "Your calendar has a later version.");
  assert.equal(removeLabel(invitation({ method: "CANCEL" })), "Remove from calendar");
  assert.equal(removeLabel(invitation({ method: "CANCEL", recurrenceId: "2026-11-27T15:00:00" })), "Remove this occurrence");
  assert.equal(
    cancelHint(invitation({ organizer: null })),
    "Removing it sends nothing to the organiser. The meeting stays in your calendar until you remove it.",
  );
});
