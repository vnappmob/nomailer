// Unit tests for list sorting, saved searches and folder commands (card p4-19); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  FLAGGED,
  UNREAD_MAIL,
  canDropFolder,
  canEmpty,
  chooseSort,
  deletionQuestion,
  directionLabel,
  emptyQuestion,
  groupsByDay,
  loadListSort,
  loadSavedSearches,
  nameProblem,
  saveListSort,
  saveSavedSearches,
  savedSearch,
  subtree,
} from "../src/lib/housekeeping.ts";

function memory(initial = {}) {
  const data = new Map(Object.entries(initial));
  return { getItem: (k) => (data.has(k) ? data.get(k) : null), setItem: (k, v) => data.set(k, String(v)), data };
}

const box = (id, name, role = null, parentId = null, total = null) => ({
  id, name, role, parentId, total, unread: null, listComplete: true,
});

test("the list order is kept and read back safely", () => {
  const s = memory();
  assert.deepEqual(loadListSort(() => s), { key: "date", descending: true });
  saveListSort(() => s, { key: "subject", descending: false });
  assert.deepEqual(loadListSort(() => s), { key: "subject", descending: false });
  for (const bad of ["{", "null", '{"key":"colour","descending":true}', '{"key":"size"}']) {
    assert.deepEqual(loadListSort(() => memory({ listSort: bad })), { key: "date", descending: true }, bad);
  }
  assert.deepEqual(loadListSort(() => { throw new Error("blocked"); }), { key: "date", descending: true });
});

test("choosing a key starts in its natural direction and choosing it again turns it round", () => {
  let sort = { key: "date", descending: true };
  sort = chooseSort(sort, "from");
  assert.deepEqual(sort, { key: "from", descending: false });
  assert.equal(directionLabel(sort), "A to Z");
  sort = chooseSort(sort, "from");
  assert.equal(directionLabel(sort), "Z to A");
  assert.deepEqual(chooseSort(sort, "size"), { key: "size", descending: true });
  assert.equal(directionLabel({ key: "flagged", descending: true }), "Flagged on top");
});

test("day groups show only in date order, for messages and conversations alike (card ux-19)", () => {
  assert.equal(groupsByDay({ key: "date", descending: true }), true);
  assert.equal(groupsByDay({ key: "date", descending: false }), true);
  for (const key of ["from", "subject", "size", "flagged"]) {
    assert.equal(groupsByDay({ key, descending: true }), false, key);
  }
});

test("saved searches keep Flagged first and relative dates as a choice", () => {
  const s = memory();
  assert.deepEqual(loadSavedSearches(() => s, 1).map((x) => x.id), ["unread-mail", "flagged"]);
  const week = savedSearch("s1", " Invoices ", " from:acme ", { from: "", unread: true, after: 5, before: null, hasAttachment: false }, "week");
  assert.deepEqual(week, { id: "s1", name: "Invoices", text: "from:acme", filters: { unread: true }, date: "week" });
  const custom = savedSearch("s2", "Q3", "", { after: 10, before: 20 }, "custom");
  assert.deepEqual(custom.filters, { after: 10, before: 20 });
  saveSavedSearches(() => s, 1, [FLAGGED, week, custom]);
  assert.equal(JSON.parse(s.data.get("savedSearches:1")).length, 2);
  assert.deepEqual(loadSavedSearches(() => s, 1).map((x) => x.name), ["Unread Mail", "Flagged", "Invoices", "Q3"]);
  assert.deepEqual(loadSavedSearches(() => s, 2).map((x) => x.id), ["unread-mail", "flagged"]);
  assert.deepEqual(loadSavedSearches(() => memory({ "savedSearches:1": "[1,{}]" }), 1).length, 2);
  const list = loadSavedSearches(() => s, 1);
  assert.equal(nameProblem("invoices", list), "A saved search with that name exists.");
  assert.equal(nameProblem("invoices", list, "s1"), null);
  assert.equal(nameProblem("FLAGGED", list), "A saved search with that name exists.");
  assert.equal(nameProblem("unread mail", list), "A saved search with that name exists.");
  // Neither built-in is stored.
  saveSavedSearches(() => s, 3, [UNREAD_MAIL, FLAGGED]);
  assert.equal(JSON.parse(s.data.get("savedSearches:3")).length, 0);
  assert.equal(nameProblem("  ", list), "Enter a name for the search.");
});

test("folders under a folder, drops and the standard folders", () => {
  const all = [box(1, "Inbox", "inbox"), box(2, "Projects"), box(3, "2027", null, 2), box(4, "Q1", null, 3), box(5, "Junk", "junk"), box(6, "Deleted Items", "trash")];
  assert.deepEqual([...subtree(all, 2)].sort(), [2, 3, 4]);
  assert.equal(canDropFolder(all, all[1], 4), false, "not into a folder under it");
  assert.equal(canDropFolder(all, all[1], 2), false, "not into itself");
  assert.equal(canDropFolder(all, all[1], 1), true);
  assert.equal(canDropFolder(all, all[1], null), false, "already at the top");
  assert.equal(canDropFolder(all, all[2], null), true);
  assert.equal(canDropFolder(all, all[0], 2), false, "the Inbox does not move");
  assert.equal(canEmpty(all[4]) && canEmpty(all[5]) && !canEmpty(all[1]), true);
});

test("the confirmations name the folder and the count", () => {
  assert.match(deletionQuestion("Projects", "deletedItems").text, /“Projects” and everything in it to Deleted Items/);
  assert.match(deletionQuestion("Projects", "permanently").text, /can't be undone/);
  assert.equal(emptyQuestion(box(6, "Deleted Items", "trash", null, 12), 2).text,
    "Permanently delete 12 messages and 2 folders in Deleted Items? This can't be undone.");
  assert.equal(emptyQuestion(box(5, "Junk", "junk", null, 1), 0).text,
    "Permanently delete 1 message in Junk? This can't be undone.");
});
