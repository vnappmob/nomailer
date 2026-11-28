// Unit tests for the list and reader formatting helpers; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { fileKind, initials, mailboxTree, senderTint } from "../src/lib/format.ts";

test("initials come from the first and last word of the name", () => {
  assert.equal(initials({ name: "Lan Nguyen", email: "lan@example.test" }), "LN");
  assert.equal(initials({ name: "Nguyễn Văn Ánh", email: "a@example.test" }), "NÁ");
  assert.equal(initials({ name: "Harbor", email: "h@example.test" }), "H");
  assert.equal(initials({ name: "\"Billing\" (Harbor Supplies)", email: "b@example.test" }), "BS");
});

test("without a name, initials come from the address", () => {
  assert.equal(initials({ name: null, email: "pilot.users@example.test" }), "PI");
  assert.equal(initials({ name: "  ", email: "x@example.test" }), "X");
  assert.equal(initials({ name: null, email: "@example.test" }), "?");
});

test("the tint is stable per address, ignoring case, and one of four", () => {
  const a = senderTint({ name: null, email: "Lan@Example.test" });
  assert.equal(a, senderTint({ name: "Other", email: "lan@example.test" }));
  for (const email of ["a@x.test", "b@x.test", "c@x.test", "d@x.test", "e@x.test"]) {
    assert.ok([1, 2, 3, 4].includes(senderTint({ name: null, email })));
  }
});

test("attachment kinds come from the extension, then the media type", () => {
  assert.equal(fileKind("Q4-review.pdf", "application/octet-stream").label, "PDF");
  assert.equal(fileKind("pricing-2027.xlsx", "").label, "XLS");
  assert.equal(fileKind("photo", "image/jpeg").label, "IMG");
  assert.equal(fileKind("notes.md", "text/markdown").label, "MD");
  assert.equal(fileKind("README", "application/octet-stream").label, "FILE");
});

// ux-01: friendly dates in the message list and the reading pane.
test("shortDate shows the time today, the weekday this week, else the date", async () => {
  const { shortDate } = await import("../src/lib/format.ts");
  const now = new Date(2026, 10, 22, 12, 0); // Sunday
  const at = (d) => Math.floor(d.getTime() / 1000);
  const today = new Date(2026, 10, 22, 7, 10);
  assert.equal(shortDate(at(today), now), today.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }));
  const tuesday = new Date(2026, 10, 17, 9, 0);
  assert.equal(shortDate(at(tuesday), now), tuesday.toLocaleDateString(undefined, { weekday: "short" }));
  const older = new Date(2026, 10, 15, 9, 0);
  assert.equal(shortDate(at(older), now), older.toLocaleDateString(undefined, { day: "numeric", month: "short" }));
  const lastYear = new Date(2025, 10, 15, 9, 0);
  assert.match(shortDate(at(lastYear), now), /2025/);
  assert.equal(shortDate(null, now), "");
});

test("readingDate says Today and Yesterday and never shows seconds", async () => {
  const { readingDate } = await import("../src/lib/format.ts");
  const now = new Date(2026, 10, 22, 12, 0);
  const at = (d) => Math.floor(d.getTime() / 1000);
  const t = (d) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const today = new Date(2026, 10, 22, 7, 10, 42);
  assert.equal(readingDate(at(today), now), `Today ${t(today)}`);
  const yesterday = new Date(2026, 10, 21, 23, 59, 59);
  assert.equal(readingDate(at(yesterday), now), `Yesterday ${t(yesterday)}`);
  const thursday = new Date(2026, 10, 19, 8, 0);
  assert.equal(readingDate(at(thursday), now), `${thursday.toLocaleDateString(undefined, { weekday: "short" })} ${t(thursday)}`);
  const older = new Date(2026, 9, 2, 8, 0);
  assert.ok(readingDate(at(older), now).endsWith(t(older)));
  assert.doesNotMatch(readingDate(at(today), now), /:42/);
  // Midnight: a message from 00:00 today is today, not yesterday.
  assert.equal(readingDate(at(new Date(2026, 10, 22, 0, 0)), now).startsWith("Today"), true);
});

test("On this computer comes after every server folder (card ux-41)", () => {
  const box = (id, name, role, parentId = null, local = false) => ({
    id, name, role, parentId, total: 0, unread: 0, listComplete: true, local,
  });
  const tree = mailboxTree([
    box(20, "On this computer", null, null, true),
    box(21, "Inbox", null, 20, true),
    box(6, "Zeta", null),
    box(1, "Inbox", "inbox"),
  ]);
  assert.deepEqual(tree.map((n) => [n.mailbox.id, n.depth]), [[1, 0], [6, 0], [20, 0], [21, 1]]);
});
