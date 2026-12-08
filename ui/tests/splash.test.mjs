// Unit tests for removing the launch splash; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { removeSplash, SPLASH_FADE_FALLBACK_MS } from "../src/lib/splash.ts";

function fake({ reducedMotion = false, present = true } = {}) {
  const log = { classes: [], removed: 0, ended: null, timers: [] };
  const el = {
    classList: { add: (c) => log.classes.push(c) },
    remove: () => void log.removed++,
    addEventListener: (_t, fn) => void (log.ended = fn),
  };
  const host = {
    getElementById: (id) => (present && id === "splash" ? el : null),
    reducedMotion: () => reducedMotion,
    later: (fn, ms) => void log.timers.push({ fn, ms }),
  };
  return { host, log };
}

test("the splash fades out and is removed when the fade ends", () => {
  const { host, log } = fake();
  removeSplash(host);
  assert.deepEqual(log.classes, ["done"]);
  assert.equal(log.removed, 0);
  log.ended();
  assert.equal(log.removed, 1);
});

test("the splash is removed after the fallback delay when no transition ends", () => {
  const { host, log } = fake();
  removeSplash(host);
  assert.equal(log.timers.length, 1);
  assert.equal(log.timers[0].ms, SPLASH_FADE_FALLBACK_MS);
  log.timers[0].fn();
  assert.equal(log.removed, 1);
});

test("with reduced motion it is removed at once, with no fade", () => {
  const { host, log } = fake({ reducedMotion: true });
  removeSplash(host);
  assert.equal(log.removed, 1);
  assert.deepEqual(log.classes, []);
  assert.equal(log.timers.length, 0);
});

test("without a splash nothing happens", () => {
  const { host, log } = fake({ present: false });
  removeSplash(host);
  assert.equal(log.removed, 0);
  assert.equal(log.timers.length, 0);
});
