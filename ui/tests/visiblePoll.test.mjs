// Unit tests for the outbox poll that pauses while the window is hidden
// (card p2-35). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { visiblePoll } from "../src/lib/visiblePoll.ts";

function fakePage(hidden = false) {
  const listeners = new Set();
  return {
    hidden,
    addEventListener: (_type, fn) => listeners.add(fn),
    removeEventListener: (_type, fn) => listeners.delete(fn),
    set(hiddenNow) {
      this.hidden = hiddenNow;
      for (const fn of [...listeners]) fn();
    },
    listeners,
  };
}

/** Timers driven by hand: `tick()` fires every running interval once. */
function fakeTimers() {
  const running = new Map();
  let next = 1;
  return {
    setInterval(run, ms) {
      const id = next++;
      running.set(id, { run, ms });
      return id;
    },
    clearInterval(id) {
      running.delete(id);
    },
    tick() {
      for (const { run } of [...running.values()]) run();
    },
    running,
  };
}

test("a visible window polls on the interval", () => {
  const page = fakePage();
  const timers = fakeTimers();
  let reads = 0;
  visiblePoll(() => reads++, 3000, page, timers);
  assert.equal(reads, 0);
  assert.deepEqual([...timers.running.values()].map((t) => t.ms), [3000]);
  timers.tick();
  timers.tick();
  assert.equal(reads, 2);
});

test("a hidden window does not poll, and reads at once when shown", () => {
  const page = fakePage();
  const timers = fakeTimers();
  let reads = 0;
  visiblePoll(() => reads++, 3000, page, timers);
  page.set(true);
  assert.equal(timers.running.size, 0);
  timers.tick();
  assert.equal(reads, 0);
  page.set(false);
  assert.equal(reads, 1, "read again as soon as the window shows");
  assert.equal(timers.running.size, 1);
  timers.tick();
  assert.equal(reads, 2);
});

test("a window hidden at the start polls only once shown", () => {
  const page = fakePage(true);
  const timers = fakeTimers();
  let reads = 0;
  visiblePoll(() => reads++, 3000, page, timers);
  assert.equal(timers.running.size, 0);
  page.set(false);
  assert.equal(reads, 1);
  assert.equal(timers.running.size, 1);
});

test("a repeated visible event starts no second timer", () => {
  const page = fakePage();
  const timers = fakeTimers();
  let reads = 0;
  visiblePoll(() => reads++, 3000, page, timers);
  page.set(false);
  assert.equal(timers.running.size, 1);
  assert.equal(reads, 0);
});

test("stopping removes the timer and the listener", () => {
  const page = fakePage();
  const timers = fakeTimers();
  let reads = 0;
  const stop = visiblePoll(() => reads++, 3000, page, timers);
  stop();
  assert.equal(timers.running.size, 0);
  assert.equal(page.listeners.size, 0);
  page.set(true);
  page.set(false);
  assert.equal(reads, 0);
});
