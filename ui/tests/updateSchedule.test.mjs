// Unit tests for the update check schedule (card rel-06).
import assert from "node:assert/strict";
import { test } from "node:test";
import { createScheduler, CHECK_EVERY_MS, RETRY_AFTER_MS, TICK_MS } from "../src/lib/updateSchedule.ts";

function rig(results) {
  let t = 0;
  const timers = new Map();
  let id = 0;
  let calls = 0;
  let release = null;
  const s = createScheduler({
    check: () => {
      calls++;
      if (release === "hold") return new Promise((r) => (release = r));
      return Promise.resolve(results.length ? results.shift() : true);
    },
    now: () => t,
    setTimer: (fn, ms) => {
      timers.set(++id, { fn, at: t + ms });
      return id;
    },
    clearTimer: (h) => timers.delete(h),
  });
  const advance = async (ms) => {
    const end = t + ms;
    for (;;) {
      const due = [...timers.entries()].filter(([, v]) => v.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
      if (!due) break;
      timers.delete(due[0]);
      t = Math.max(t, due[1].at);
      due[1].fn();
      await Promise.resolve();
      await Promise.resolve();
    }
    t = end;
  };
  return { s, advance, calls: () => calls, hold: () => (release = "hold"), release: () => release(true) };
}

test("checks at start-up and then every hour", async () => {
  const r = rig([]);
  await r.s.start();
  assert.equal(r.calls(), 1);
  await r.advance(CHECK_EVERY_MS - TICK_MS);
  assert.equal(r.calls(), 1);
  await r.advance(2 * TICK_MS);
  assert.equal(r.calls(), 2);
  r.s.stop();
});

test("focus checks only when the last attempt is an hour old", async () => {
  const r = rig([]);
  await r.s.start();
  await r.s.nudge();
  assert.equal(r.calls(), 1);
  r.s.stop();
  const q = rig([]);
  await q.s.start();
  await q.advance(CHECK_EVERY_MS);
  assert.equal(q.calls(), 2);
  q.s.stop();
});

test("a failed check is retried once after a minute, then waits for the hour", async () => {
  const r = rig([false, false]);
  await r.s.start();
  assert.equal(r.calls(), 1);
  await r.advance(RETRY_AFTER_MS);
  assert.equal(r.calls(), 2);
  await r.advance(RETRY_AFTER_MS * 5);
  assert.equal(r.calls(), 2);
  r.s.stop();
});

test("never two checks at once", async () => {
  const r = rig([]);
  r.hold();
  const first = r.s.start();
  await r.s.nudge();
  await r.advance(CHECK_EVERY_MS * 2);
  assert.equal(r.calls(), 1);
  r.release();
  await first;
  r.s.stop();
});

test("stop cancels the timers", async () => {
  const r = rig([false]);
  await r.s.start();
  r.s.stop();
  await r.advance(CHECK_EVERY_MS * 3);
  assert.equal(r.calls(), 1);
});
