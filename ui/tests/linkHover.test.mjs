// Unit tests for the hover-chip watcher of message frames (cards ux-101 and
// perf-02): its timer runs only while the pointer is over a frame or a frame
// holds the focus, and the page hears no event from inside a frame. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ACTIVE_MS, PERIOD_MS, RESTING_MS, createLinkHover } from "../src/lib/linkHover.ts";

/** An event target whose listeners tests fire by hand. */
function target(extra = {}) {
  const listeners = new Map();
  return {
    ...extra,
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    fire(type) {
      for (const fn of [...(listeners.get(type) ?? [])]) fn();
    },
    count() {
      let n = 0;
      for (const set of listeners.values()) n += set.size;
      return n;
    },
  };
}

/** Timers driven by hand on a fake clock. */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const pending = new Map();
  return {
    setTimeout(run, ms) {
      const id = next++;
      pending.set(id, { run, at: now + ms });
      return id;
    },
    clearTimeout(id) {
      pending.delete(id);
    },
    now: () => now,
    /** Moves the clock on, running every timer that falls due, in order. */
    advance(ms) {
      const end = now + ms;
      for (;;) {
        let first = null;
        for (const [id, t] of pending) if (t.at <= end && (first === null || t.at < first[1].at)) first = [id, t];
        if (!first) break;
        pending.delete(first[0]);
        now = first[1].at;
        first[1].run();
      }
      now = end;
    },
    pending,
  };
}

function setup() {
  const page = target({ activeElement: null, visibilityState: "visible", focused: true });
  page.hasFocus = () => page.focused;
  const win = target();
  const timers = fakeTimers();
  const links = new Map();
  const under = new Map();
  let reads = 0;
  const read = (frame) => {
    reads += 1;
    return links.get(frame) ?? null;
  };
  const watcher = createLinkHover(read, (frame) => under.get(frame) ?? null, page, win, timers);
  const frame = (hovered = false) => ({ hovered, matches() { return this.hovered; } });
  return { page, win, timers, links, under, watcher, frame, reads: () => reads };
}

const link = (href) => ({ href, rect: { left: 10, top: 20, right: 60, bottom: 30 } });

test("with no pointer over a frame and no focus in one, the timer stops and reads nothing more", () => {
  const t = setup();
  const reports = [];
  t.watcher.watch(t.frame(), (l) => reports.push(l));
  t.timers.advance(PERIOD_MS);
  assert.equal(t.watcher.period, null);
  const before = t.reads();
  t.timers.advance(600_000);
  assert.equal(t.reads(), before, "nothing is read while nothing can change");
  t.page.fire("mousemove");
  t.timers.advance(PERIOD_MS);
  assert.equal(t.watcher.period, null, "a move in the page that does not reach a frame stops again");
  assert.deepEqual(reports, []);
});

test("the pointer entering a frame, which the page does not hear, is caught by the move before it", () => {
  const t = setup();
  const reports = [];
  const f = t.frame();
  t.watcher.watch(f, (l) => reports.push(l));
  t.timers.advance(PERIOD_MS);
  t.page.fire("mouseout");
  f.hovered = true;
  t.under.set(f, "p");
  t.timers.advance(PERIOD_MS);
  assert.equal(t.watcher.period, PERIOD_MS, "over the frame: fast");
  t.links.set(f, link("https://example.test/a"));
  t.under.set(f, "a");
  t.timers.advance(PERIOD_MS);
  assert.equal(reports.at(-1)?.href, "https://example.test/a");
  t.timers.advance(PERIOD_MS * 10);
  assert.equal(reports.length, 1, "an unchanged link is not reported again");
  f.hovered = false;
  t.links.delete(f);
  t.page.fire("mousemove");
  t.timers.advance(PERIOD_MS);
  assert.equal(reports.at(-1), null, "back in the page: the chip clears");
  assert.equal(t.watcher.period, null);
});

test("a pointer resting over a frame slows down, and moving in it speeds up again", () => {
  const t = setup();
  const reports = [];
  const f = t.frame(true);
  t.under.set(f, "p");
  t.watcher.watch(f, (l) => reports.push(l));
  t.timers.advance(ACTIVE_MS + 2 * PERIOD_MS);
  assert.equal(t.watcher.period, RESTING_MS);
  t.under.set(f, "a");
  t.links.set(f, link("https://example.test/moved"));
  t.timers.advance(RESTING_MS);
  assert.equal(reports.at(-1)?.href, "https://example.test/moved");
  assert.equal(t.watcher.period, PERIOD_MS, "the element under the pointer changed: fast again");
});

test("a focused frame keeps reading while its page has the focus, and stops without it", () => {
  const t = setup();
  const reports = [];
  const f = t.frame();
  t.watcher.watch(f, (l) => reports.push(l));
  t.page.activeElement = f;
  t.win.fire("blur");
  t.timers.advance(0);
  assert.equal(t.watcher.period, PERIOD_MS);
  t.timers.advance(ACTIVE_MS + PERIOD_MS);
  assert.equal(t.watcher.period, RESTING_MS);
  t.links.set(f, link("https://example.test/tabbed"));
  t.timers.advance(RESTING_MS);
  assert.equal(reports.at(-1)?.href, "https://example.test/tabbed", "a link reached with the keyboard still shows");
  t.page.focused = false;
  t.timers.advance(RESTING_MS);
  assert.equal(t.watcher.period, null, "another app has the focus: nothing to read");
  t.page.focused = true;
  t.win.fire("focus");
  t.timers.advance(0);
  assert.equal(t.watcher.period, PERIOD_MS);
  t.page.activeElement = null;
  t.page.fire("focusin");
  t.timers.advance(PERIOD_MS);
  assert.equal(t.watcher.period, null);
});

test("a hidden page stops the timer, and showing it again reads at once", () => {
  const t = setup();
  const f = t.frame(true);
  t.watcher.watch(f, () => {});
  t.page.visibilityState = "hidden";
  t.timers.advance(PERIOD_MS);
  assert.equal(t.watcher.period, null);
  const before = t.reads();
  t.timers.advance(600_000);
  assert.equal(t.reads(), before);
  t.page.visibilityState = "visible";
  t.page.fire("visibilitychange");
  t.timers.advance(0);
  assert.equal(t.watcher.period, PERIOD_MS);
});

test("removing the last frame stops the timer, clears its chip and removes every listener", () => {
  const t = setup();
  const reports = [];
  const f = t.frame(true);
  t.links.set(f, link("https://example.test/b"));
  const action = t.watcher.watch(f, (l) => reports.push(l));
  t.timers.advance(PERIOD_MS);
  assert.equal(reports.at(-1)?.href, "https://example.test/b");
  action.destroy();
  assert.equal(reports.at(-1), null);
  assert.equal(t.watcher.period, null);
  assert.equal(t.page.count() + t.win.count(), 0);
  assert.equal(t.timers.pending.size, 0);
});
