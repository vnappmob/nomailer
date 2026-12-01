// Unit tests for the per-account "show mailbox space in the folder pane"
// choice (card ux-70). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { QUOTA_TOGGLE_SHOWN, loadQuotaLine, quotaLineKey, saveQuotaLine } from "../src/lib/quotaPref.ts";

function memory(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    map,
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => void map.set(k, String(v)),
    removeItem: (k) => void map.delete(k),
  };
}

test("the choice is off until it is saved", () => {
  const s = memory();
  assert.equal(loadQuotaLine(() => s, 1), false);
});

test("each account keeps its own choice", () => {
  const s = memory();
  saveQuotaLine(() => s, 1, true);
  assert.equal(loadQuotaLine(() => s, 1), true);
  assert.equal(loadQuotaLine(() => s, 2), false);
  saveQuotaLine(() => s, 2, true);
  saveQuotaLine(() => s, 1, false);
  assert.equal(loadQuotaLine(() => s, 1), false);
  assert.equal(loadQuotaLine(() => s, 2), true);
});

test("turning it off removes the entry", () => {
  const s = memory();
  saveQuotaLine(() => s, 7, true);
  assert.ok(s.map.has(quotaLineKey(7)));
  saveQuotaLine(() => s, 7, false);
  assert.equal(s.map.size, 0);
});

test("a value other than the one saved reads as off", () => {
  const s = memory({ [quotaLineKey(3)]: "yes" });
  assert.equal(loadQuotaLine(() => s, 3), false);
});

test("unavailable storage reads as off and does not throw", () => {
  const broken = () => {
    throw new Error("blocked");
  };
  assert.equal(loadQuotaLine(broken, 1), false);
  assert.doesNotThrow(() => saveQuotaLine(broken, 1, true));
});

test("the toggle stays hidden until the folder pane's quota line ships", () => {
  assert.equal(QUOTA_TOGGLE_SHOWN, false);
});
