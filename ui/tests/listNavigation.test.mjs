// Unit tests for card ux-49: the row opened after rows leave the list.
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { nextAfterRemoval } from "../src/lib/listKeys.ts";

const order = [1, 2, 3, 4, 5];

test("one row removed: the one below opens, the one above for the last row", () => {
  assert.equal(nextAfterRemoval(order, [3]), 4);
  assert.equal(nextAfterRemoval(order, [1]), 2);
  assert.equal(nextAfterRemoval(order, [5]), 4);
});

test("a multiple selection: the row after the last removed one, else the nearest above it", () => {
  assert.equal(nextAfterRemoval(order, [2, 4]), 5);
  assert.equal(nextAfterRemoval(order, [4, 2]), 5);
  assert.equal(nextAfterRemoval(order, [2, 3]), 4);
  assert.equal(nextAfterRemoval(order, [3, 4, 5]), 2);
  assert.equal(nextAfterRemoval(order, [1, 5]), 4);
});

test("nothing left, or nothing of the list removed", () => {
  assert.equal(nextAfterRemoval(order, order), null);
  assert.equal(nextAfterRemoval([7], [7]), null);
  assert.equal(nextAfterRemoval(order, [9]), null);
  assert.equal(nextAfterRemoval([], [1]), null);
});
