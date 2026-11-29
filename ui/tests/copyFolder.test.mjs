// Unit tests for copying a folder to another account (card ux-61, D66); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { acceptsCopy, canCopyFolder, copyTargets, descendants, stillListing } from "../src/lib/copyFolder.ts";

const accounts = [
  { id: 1, name: "Work", parentId: null },
  { id: 2, name: "Old mail", parentId: null },
  { id: 3, name: "Team", parentId: 1 },
  { id: 4, name: "Holidays", parentId: null, mail: false },
];

const box = (id, name, parentId = null, extra = {}) => ({
  id, name, role: null, parentId, total: 0, unread: 0, listComplete: true, ...extra,
});

test("a copy goes to the user's other own accounts with mail", () => {
  assert.deepEqual(copyTargets(accounts, 2).map((a) => a.id), [1]);
  assert.deepEqual(copyTargets(accounts, 1).map((a) => a.id), [2]);
  assert.equal(canCopyFolder(accounts, accounts[1]), true);
  // A linked account's folders offer no copy, nor does a lone account.
  assert.equal(canCopyFolder(accounts, accounts[2]), false);
  assert.equal(canCopyFolder([accounts[0], accounts[2], accounts[3]], accounts[0]), false);
});

test("subfolders at any depth come along, and folders still listing are named", () => {
  const folders = [box(1, "Projects"), box(2, "A", 1), box(3, "Deep", 2), box(4, "Other")];
  assert.deepEqual(descendants(folders, folders[0]).map((m) => m.name), ["A", "Deep"]);
  assert.deepEqual(descendants(folders, folders[3]), []);
  const listing = [box(1, "Projects", null, { backfill: { stored: 10, done: true } }), box(2, "A", 1, { backfill: { stored: 3, done: false } }), box(5, "Local", null, { local: true, backfill: { stored: 0, done: false } })];
  assert.deepEqual(stillListing(listing), ["A"]);
});

test("a dragged folder is accepted as a copy only by another own account's server folders", () => {
  assert.equal(acceptsCopy(accounts, 2, 1, box(10, "Archive")), true);
  assert.equal(acceptsCopy(accounts, 2, 1, null), true);
  assert.equal(acceptsCopy(accounts, 2, 2, box(10, "Archive")), false);
  assert.equal(acceptsCopy(accounts, 2, 3, box(10, "Archive")), false);
  assert.equal(acceptsCopy(accounts, 2, 4, null), false);
  assert.equal(acceptsCopy(accounts, 2, 1, box(10, "Local", null, { local: true })), false);
  assert.equal(acceptsCopy(accounts, 2, 1, box(10, "Read", null, { readOnly: true })), false);
  assert.equal(acceptsCopy(accounts, 2, 1, box(10, "Shared", null, { rights: ["mayReadItems"] })), false);
});
