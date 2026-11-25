// Unit tests for the page's side of push in the web client. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { followVisibility, parseSyncError } from "../src/bridge/webPush.ts";

function fakeDocument(state) {
  const listeners = new Set();
  return {
    visibilityState: state,
    addEventListener: (_type, l) => listeners.add(l),
    removeEventListener: (_type, l) => listeners.delete(l),
    change(next) {
      this.visibilityState = next;
      for (const l of listeners) l();
    },
    listeners,
  };
}

test("visibility is reported at once and on every change, until stopped", () => {
  const doc = fakeDocument("hidden");
  const seen = [];
  const stop = followVisibility(doc, (v) => seen.push(v));
  doc.change("visible");
  doc.change("hidden");
  doc.change("prerender");
  assert.deepEqual(seen, [false, true, false, true]);
  stop();
  assert.equal(doc.listeners.size, 0);
  doc.change("hidden");
  assert.equal(seen.length, 4);
});

test("sync events from the core are read into the bridge's shape", () => {
  assert.deepEqual(parseSyncError('{"accountId":3,"error":{"kind":"auth","message":"Sign in again."}}'), {
    accountId: 3,
    error: { kind: "auth", message: "Sign in again." },
  });
  assert.deepEqual(parseSyncError('{"accountId":3,"error":null}'), { accountId: 3, error: null });
  // An unknown kind is shown as an ordinary error.
  assert.equal(parseSyncError('{"accountId":1,"error":{"kind":"odd","message":"x"}}')?.error?.kind, "other");
});

test("anything else is ignored", () => {
  for (const text of ["", "not json", "null", "[]", '{"error":null}', '{"accountId":"1","error":null}', '{"accountId":1}', '{"accountId":1,"error":{"kind":"auth"}}']) {
    assert.equal(parseSyncError(text), null, text);
  }
});
