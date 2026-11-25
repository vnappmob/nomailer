// Unit tests for the message list's background download (card ux-33, D49);
// run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ANNOUNCE_EVERY_MS,
  announced,
  backfills,
  folderComplete,
  progressPercent,
  progressText,
  showsProgress,
  withCoverage,
} from "../src/lib/backfill.ts";

const folder = (over = {}) => ({
  id: 1,
  name: "Inbox",
  role: "inbox",
  parentId: null,
  total: 8315,
  unread: 3,
  listComplete: false,
  ...over,
});

test("an account without the background download keeps Load older", () => {
  const old = folder();
  assert.equal(backfills(old), false);
  assert.equal(showsProgress(old), false);
  assert.equal(folderComplete(old), false);
  assert.equal(folderComplete(folder({ listComplete: true })), true);
  assert.equal(backfills(null), false);
});

test("a folder being downloaded shows its progress until it is complete", () => {
  const running = folder({ backfill: { stored: 1240, done: false } });
  assert.equal(backfills(running), true);
  assert.equal(showsProgress(running), true);
  // The old listing mark does not count for such a folder.
  assert.equal(folderComplete({ ...running, listComplete: true }), false);
  const done = folder({ backfill: { stored: 8315, done: true } });
  assert.equal(showsProgress(done), false);
  assert.equal(folderComplete(done), true);
  // A folder the server reports empty shows its empty state instead.
  assert.equal(showsProgress(folder({ total: 0, backfill: { stored: 0, done: false } })), false);
});

test("the row counts with separators, never past the server's total", () => {
  assert.equal(progressText(1240, 8315, false), "Downloading older messages… 1,240 of 8,315");
  assert.equal(progressText(9000, 8315, false), "Downloading older messages… 8,315 of 8,315");
  assert.equal(progressText(12, null, false), "Downloading older messages… 12");
  assert.equal(progressText(1240, 8315, true), "Older messages download when you're back online.");
  assert.equal(progressPercent(1240, 8315), 14);
  assert.equal(progressPercent(9000, 8315), 100);
  assert.equal(progressPercent(5, null), null);
});

test("a coverage event updates only its folder", () => {
  const list = [folder(), folder({ id: 2, name: "Sent", role: "sent", total: 10 })];
  const next = withCoverage(list, { accountId: 1, mailboxId: 2, stored: 7, total: 11, done: false });
  assert.notEqual(next, list);
  assert.deepEqual(next[1].backfill, { stored: 7, done: false });
  assert.equal(next[1].total, 11);
  assert.equal(next[0], list[0]);
  // A missing total keeps the one known.
  const kept = withCoverage(list, { accountId: 1, mailboxId: 2, stored: 7, total: null, done: true });
  assert.equal(kept[1].total, 10);
  assert.equal(withCoverage(list, { accountId: 1, mailboxId: 9, stored: 1, total: 1, done: true }), list);
});

test("the screen reader hears the progress at most once a minute", () => {
  const first = announced(null, "a", 1000);
  assert.deepEqual(first, { text: "a", at: 1000 });
  assert.equal(announced(first, "b", 1000 + ANNOUNCE_EVERY_MS - 1), first);
  assert.deepEqual(announced(first, "b", 1000 + ANNOUNCE_EVERY_MS), { text: "b", at: 1000 + ANNOUNCE_EVERY_MS });
  assert.equal(announced(first, "a", 999_999), first);
});
