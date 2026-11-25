// Unit tests for the texts of files in and out (card p4-20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { exportProgressText, exportedText } from "../src/lib/filesInOut.ts";

const base = { done: 0, total: 0, skipped: 0, name: null, error: null };

test("a running export says how far it is, with the total when it is known", () => {
  assert.equal(exportProgressText({ ...base, state: "running", done: 1240, total: 9912 }, "Archive"), "Exporting Archive… 1,240 of 9,912");
  assert.equal(exportProgressText({ ...base, state: "running", done: 12 }, "Archive"), "Exporting Archive… 12");
});

test("the end names the file and what was left out", () => {
  assert.equal(
    exportProgressText({ ...base, state: "done", done: 3, name: "Inbox.mbox", skipped: 2 }, "Inbox"),
    "Exported 3 messages from Inbox to Inbox.mbox. 2 messages were not readable and left out.",
  );
  assert.equal(exportProgressText({ ...base, state: "done", done: 1, name: "a.mbox" }, "A"), "Exported 1 message from A to a.mbox.");
});

test("a cancelled export says no file was kept; a failed one says why", () => {
  assert.ok(exportProgressText({ ...base, state: "cancelled" }, "Inbox").includes("No file was kept"));
  assert.equal(exportProgressText({ ...base, state: "failed", error: "Cannot write the file: disk full" }, "Inbox"), "Cannot write the file: disk full");
  assert.ok(exportProgressText({ ...base, state: "failed" }, "Inbox").includes("failed"));
});

test("contacts and events are counted", () => {
  assert.equal(exportedText("contacts", { name: "Contacts.vcf", count: 1 }), "Exported 1 contact to Contacts.vcf.");
  assert.equal(exportedText("events", { name: "Work.ics", count: 1200 }), "Exported 1,200 events to Work.ics.");
});
