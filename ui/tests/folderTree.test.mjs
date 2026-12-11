// Unit tests for collapsing folders with subfolders (card ux-69). Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { mailboxTree } from "../src/lib/format.ts";
import {
  ancestorIds,
  combinedUnread,
  descendantIds,
  FOLDER_TREE_KEY,
  headerFolder,
  loadOpenFolders,
  parentIds,
  revealFolder,
  saveOpenFolders,
  selectionAfterCollapse,
  setOpen,
  setSubtreeOpen,
  subtreeWouldChange,
  treeKey,
  visibleRows,
} from "../src/lib/folderTree.ts";

const box = (id, name, parentId = null, unread = 0, role = null) => ({ id, name, role, parentId, total: unread, unread, listComplete: true });
// Inbox; Work (Alpha (Deep), Beta); Zed
const boxes = [
  box(1, "Inbox", null, 2, "inbox"),
  box(2, "Work", null, 0),
  box(3, "Alpha", 2, 1),
  box(4, "Deep", 3, 4),
  box(5, "Beta", 2, 0),
  box(6, "Zed", null, 0),
];
const names = (rows) => rows.map((r) => r.mailbox.name);

test("every folder with subfolders is closed until the user opens it", () => {
  const rows = visibleRows(mailboxTree(boxes), {});
  assert.deepEqual(names(rows), ["Inbox", "Work", "Zed"]);
  assert.deepEqual(rows.map((r) => [r.hasChildren, r.open]), [[false, false], [true, false], [false, false]]);
});

test("opening a folder shows its subfolders, each with its own state", () => {
  const rows = visibleRows(mailboxTree(boxes), { 2: true });
  assert.deepEqual(names(rows), ["Inbox", "Work", "Alpha", "Beta", "Zed"]);
  assert.equal(rows[2].hasChildren, true);
  assert.equal(rows[2].open, false);
  assert.deepEqual(names(visibleRows(mailboxTree(boxes), { 2: true, 3: true })), ["Inbox", "Work", "Alpha", "Deep", "Beta", "Zed"]);
});

test("a folder opened under a closed folder stays hidden, and keeps its state", () => {
  const rows = visibleRows(mailboxTree(boxes), { 3: true });
  assert.deepEqual(names(rows), ["Inbox", "Work", "Zed"]);
});

test("showing all folders ignores the state (a search)", () => {
  assert.deepEqual(names(visibleRows(mailboxTree(boxes), {}, true)), ["Inbox", "Work", "Alpha", "Deep", "Beta", "Zed"]);
});

test("a closed folder counts the unread mail of every folder under it, Drafts keep their own", () => {
  assert.equal(combinedUnread(boxes, 2), 5);
  assert.equal(combinedUnread(boxes, 3), 5);
  assert.equal(combinedUnread(boxes, 5), 0);
  const drafts = [box(1, "Drafts", null, 3, "drafts"), box(2, "Old", 1, 7)];
  assert.equal(combinedUnread(drafts, 1), 3);
  assert.equal(combinedUnread(boxes, 99), 0);
});

test("ancestors and descendants", () => {
  assert.deepEqual(ancestorIds(boxes, 4), [3, 2]);
  assert.deepEqual([...descendantIds(boxes, 2)].sort(), [3, 4, 5]);
  assert.deepEqual([...descendantIds(boxes, 6)], []);
});

test("choosing a folder opens the folders above it and changes nothing else", () => {
  assert.deepEqual(revealFolder({ 6: false }, boxes, 4), { 6: false, 3: true, 2: true });
  const open = { 2: true };
  assert.equal(revealFolder(open, boxes, 5), open);
});

test("the state is remembered and a damaged value is ignored", () => {
  const store = new Map();
  const storage = () => ({ getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) });
  assert.deepEqual(loadOpenFolders(storage), {});
  saveOpenFolders(storage, setOpen(setOpen({}, 2, true), 3, false));
  assert.deepEqual(loadOpenFolders(storage), { 2: true, 3: false });
  store.set(FOLDER_TREE_KEY, "[1,2]");
  assert.deepEqual(loadOpenFolders(storage), {});
  store.set(FOLDER_TREE_KEY, '{"2":"yes","x":true,"4":true}');
  assert.deepEqual(loadOpenFolders(storage), { 4: true });
  store.set(FOLDER_TREE_KEY, "{");
  assert.deepEqual(loadOpenFolders(storage), {});
  assert.deepEqual(loadOpenFolders(() => { throw new Error("blocked"); }), {});
  assert.doesNotThrow(() => saveOpenFolders(() => { throw new Error("blocked"); }, {}));
});

test("Right opens, then goes to the first subfolder; Left closes, then goes to the parent", () => {
  const rows = (open) => visibleRows(mailboxTree(boxes), open);
  assert.deepEqual(treeKey(rows({}), boxes, 2, "ArrowRight"), { do: "open" });
  assert.deepEqual(treeKey(rows({ 2: true }), boxes, 2, "ArrowRight"), { do: "focus", id: 3 });
  assert.equal(treeKey(rows({}), boxes, 1, "ArrowRight"), null);
  assert.deepEqual(treeKey(rows({ 2: true }), boxes, 2, "ArrowLeft"), { do: "close" });
  assert.deepEqual(treeKey(rows({ 2: true }), boxes, 5, "ArrowLeft"), { do: "focus", id: 2 });
  assert.deepEqual(treeKey(rows({ 2: true }), boxes, 3, "ArrowLeft"), { do: "focus", id: 2 });
  assert.equal(treeKey(rows({}), boxes, 2, "ArrowLeft"), null);
});

// ---- card ux-124: expand and collapse a whole account or subtree ----

test("the folders with subfolders of an account or a subtree", () => {
  assert.deepEqual(parentIds(boxes, null), [2, 3]);
  assert.deepEqual(parentIds(boxes, 2), [2, 3]);
  assert.deepEqual(parentIds(boxes, 3), [3]);
  assert.deepEqual(parentIds(boxes, 5), []);
  assert.deepEqual(parentIds(boxes, 1), []);
});

test("expanding all opens every level, collapsing all closes every level", () => {
  const all = setSubtreeOpen({}, boxes, null, true);
  assert.deepEqual(all, { 2: true, 3: true });
  assert.deepEqual(names(visibleRows(mailboxTree(boxes), all)), ["Inbox", "Work", "Alpha", "Deep", "Beta", "Zed"]);
  assert.deepEqual(setSubtreeOpen(all, boxes, null, false), { 2: false, 3: false });
  // A subtree leaves the rest alone.
  assert.deepEqual(setSubtreeOpen({ 7: true }, boxes, 3, true), { 7: true, 3: true });
});

test("expanding or collapsing what is already so changes nothing and is dimmed", () => {
  const all = { 2: true, 3: true };
  assert.equal(setSubtreeOpen(all, boxes, null, true), all);
  assert.equal(subtreeWouldChange(all, boxes, null, true), false);
  assert.equal(subtreeWouldChange(all, boxes, null, false), true);
  assert.equal(subtreeWouldChange({}, boxes, null, false), false);
  assert.equal(subtreeWouldChange({ 2: true }, boxes, 2, true), true);
  assert.equal(subtreeWouldChange({ 2: true }, boxes, 3, false), false);
  // No subfolders at all: neither changes anything.
  const flat = [box(1, "Inbox", null, 0, "inbox"), box(2, "Sent", null, 0, "sent")];
  assert.equal(subtreeWouldChange({}, flat, null, true), false);
  assert.equal(subtreeWouldChange({}, flat, null, false), false);
});

test("collapsing a subtree around the open folder selects the outermost collapsed folder", () => {
  assert.equal(selectionAfterCollapse(boxes, null, 4), 2);
  assert.equal(selectionAfterCollapse(boxes, null, 1), null);
  assert.equal(selectionAfterCollapse(boxes, 3, 4), 3);
  assert.equal(selectionAfterCollapse(boxes, 3, 5), null);
  assert.equal(selectionAfterCollapse(boxes, 2, 2), null);
  assert.equal(selectionAfterCollapse(boxes, null, null), null);
  assert.equal(selectionAfterCollapse(boxes, null, 99), null);
});

test("an account header opens the Inbox, else the first folder, else nothing", () => {
  assert.equal(headerFolder(boxes), 1);
  assert.equal(headerFolder([box(8, "Zeta"), box(9, "Alpha")]), 9);
  assert.equal(headerFolder([]), null);
});
