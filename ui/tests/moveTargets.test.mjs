// Unit tests for the Move to folder list; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { filterTree, firstChoosable, stepChoice } from "../src/lib/moveTargets.ts";

const node = (id, name, depth) => ({
  mailbox: { id, name, role: null, parentId: null, total: null, unread: null, listComplete: true },
  depth,
});

// Inbox > Vendors, Warehouse; Drafts; Archive > 2025 > Contracts
const tree = [
  node(1, "Inbox", 0),
  node(2, "Vendors", 1),
  node(3, "Warehouse", 1),
  node(4, "Drafts", 0),
  node(5, "Archive", 0),
  node(6, "2025", 1),
  node(7, "Contracts", 2),
];
const names = (nodes) => nodes.map((n) => n.mailbox.name);

test("a blank text shows every folder", () => {
  assert.equal(filterTree(tree, ""), tree);
  assert.equal(filterTree(tree, "   "), tree);
});

test("a match keeps the folders above it, and nothing else", () => {
  assert.deepEqual(names(filterTree(tree, "vend")), ["Inbox", "Vendors"]);
  assert.deepEqual(names(filterTree(tree, "CONTRACTS")), ["Archive", "2025", "Contracts"]);
  // "Inbox" has no r but holds Vendors; "2025" has none but holds Contracts.
  assert.deepEqual(names(filterTree(tree, "r")), ["Inbox", "Vendors", "Warehouse", "Drafts", "Archive", "2025", "Contracts"]);
  assert.deepEqual(names(filterTree(tree, "zzz")), []);
});

test("accents are ignored when matching", () => {
  const t = [node(1, "Hóa đơn", 0), node(2, "Café", 0)];
  assert.deepEqual(names(filterTree(t, "hoa")), ["Hóa đơn"]);
  assert.deepEqual(names(filterTree(t, "cafe")), ["Café"]);
});

test("the first choosable folder skips disabled ones", () => {
  assert.equal(firstChoosable(tree, new Set([1, 2])), 3);
  assert.equal(firstChoosable(tree, new Set(tree.map((n) => n.mailbox.id))), null);
  assert.equal(firstChoosable([], new Set()), null);
});

test("arrow keys step through choosable folders and stop at the ends", () => {
  const off = new Set([2]);
  assert.equal(stepChoice(tree, off, null, 1), 1);
  assert.equal(stepChoice(tree, off, null, -1), 7);
  assert.equal(stepChoice(tree, off, 1, 1), 3);
  assert.equal(stepChoice(tree, off, 3, -1), 1);
  assert.equal(stepChoice(tree, off, 1, -1), 1);
  assert.equal(stepChoice(tree, off, 7, 1), 7);
  assert.equal(stepChoice(tree, off, 2, 1), 1);
  assert.equal(stepChoice([], off, null, 1), null);
});

test("đ in a folder name is matched by d and by đ", () => {
  const list = [node(1, "Hợp đồng", 0), node(2, "Đơn hàng", 0)];
  assert.deepEqual(names(filterTree(list, "hop dong")), ["Hợp đồng"]);
  assert.deepEqual(names(filterTree(list, "don h")), ["Đơn hàng"]);
  assert.deepEqual(names(filterTree(list, "Đơn h")), ["Đơn hàng"]);
});
