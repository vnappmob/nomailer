// Unit tests for the per-account "show mailbox space in the folder pane"
// choice (cards ux-70 and ux-71). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { loadQuotaLine, quotaLineKey, saveQuotaLine } from "../src/lib/quotaPref.ts";

function memory(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    map,
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => void map.set(k, String(v)),
    removeItem: (k) => void map.delete(k),
  };
}

test("the choice is on until it is turned off", () => {
  const s = memory();
  assert.equal(loadQuotaLine(() => s, 1), true);
});

test("each account keeps its own choice", () => {
  const s = memory();
  saveQuotaLine(() => s, 1, false);
  assert.equal(loadQuotaLine(() => s, 1), false);
  assert.equal(loadQuotaLine(() => s, 2), true);
  saveQuotaLine(() => s, 2, false);
  saveQuotaLine(() => s, 1, true);
  assert.equal(loadQuotaLine(() => s, 1), true);
  assert.equal(loadQuotaLine(() => s, 2), false);
});

test("turning it on again removes the entry", () => {
  const s = memory();
  saveQuotaLine(() => s, 7, false);
  assert.ok(s.map.has(quotaLineKey(7)));
  saveQuotaLine(() => s, 7, true);
  assert.equal(s.map.size, 0);
});

test("only an explicit off reads as off", () => {
  assert.equal(loadQuotaLine(() => memory({ [quotaLineKey(3)]: "0" }), 3), false);
  assert.equal(loadQuotaLine(() => memory({ [quotaLineKey(3)]: "yes" }), 3), true);
});

test("unavailable storage reads as on and does not throw", () => {
  const broken = () => {
    throw new Error("blocked");
  };
  assert.equal(loadQuotaLine(broken, 1), true);
  assert.doesNotThrow(() => saveQuotaLine(broken, 1, false));
});
