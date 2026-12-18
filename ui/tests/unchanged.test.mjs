import assert from "node:assert/strict";
import { test } from "node:test";
import { keepIfSame, sameData } from "../src/lib/unchanged.ts";

test("the same data in a new array is the same", () => {
  assert.equal(sameData([{ id: 1, tags: ["a"] }], [{ id: 1, tags: ["a"] }]), true);
  assert.equal(sameData([], []), true);
});

test("a difference anywhere is a change", () => {
  assert.equal(sameData([{ id: 1, failed: false }], [{ id: 1, failed: true }]), false);
  assert.equal(sameData([1, 2], [1, 2, 3]), false);
  assert.equal(sameData([1, 2], [2, 1]), false);
});

test("keepIfSame keeps the old value so a state assigned it does not change", () => {
  const current = [{ id: 1 }];
  assert.equal(keepIfSame(current, [{ id: 1 }]), current);
  const next = [{ id: 2 }];
  assert.equal(keepIfSame(current, next), next);
});

test("the minute poll's other states: records, nested state and a first value of null", () => {
  const quotas = { 1: { used: 5, limit: 10 } };
  assert.equal(keepIfSame(quotas, { 1: { used: 5, limit: 10 } }), quotas);
  const replies = { pending: false, error: null, rules: [{ id: "a" }] };
  assert.equal(keepIfSame(replies, { pending: false, error: null, rules: [{ id: "a" }] }), replies);
  const changed = { pending: true, error: null, rules: [{ id: "a" }] };
  assert.equal(keepIfSame(replies, changed), changed);
  const first = { pending: [], error: null };
  assert.equal(keepIfSame(null, first), first);
});
