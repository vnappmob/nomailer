// Unit tests for card p2-41: UI errors reach the shell's log. Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_LINE, MAX_PER_WINDOW, WINDOW_MS, createLimiter, formatLine, frames, installErrorLog } from "../src/lib/errorLog.ts";

test("frames keep the file name, line and column only", () => {
  const webkit = "go@tauri://localhost/assets/index-ab12.js:10:5\nrun@http://localhost:5173/src/App.svelte?t=1:7:2";
  assert.deepEqual(frames(webkit), ["index-ab12.js:10:5", "App.svelte:7:2"]);
  const v8 = "Error: x\n    at go (https://mail.example.test/assets/a.js:1:2)\n    at https://mail.example.test/b.js:3:4";
  assert.deepEqual(frames(v8), ["a.js:1:2", "b.js:3:4"]);
  assert.equal(frames(new Array(10).fill("f@x/y.js:1:1").join("\n")).length, 4);
  assert.deepEqual(frames(undefined), []);
});

test("a line names the kind, the message and the frames", () => {
  const e = new TypeError("x is undefined");
  e.stack = "f@tauri://localhost/assets/m.js:1:2";
  assert.equal(formatLine("error", e), "error: TypeError: x is undefined @ m.js:1:2");
  assert.equal(formatLine("unhandledrejection", "boom"), "unhandledrejection: boom");
  assert.equal(formatLine("unhandledrejection", { secret: "alice@example.test" }), "unhandledrejection: non-error value");
  assert.equal(formatLine("error", "", { file: "http://h/assets/q.js", line: 3, col: 4 }), "error:  @ q.js:3:4");
});

test("a line is one line and is cut", () => {
  const line = formatLine("error", new Error("a\nb\t" + "x".repeat(5000)));
  assert.ok(!/[\n\t]/.test(line));
  assert.ok(line.length <= MAX_LINE);
});

test("the limiter lets 20 lines through a minute, counts the rest, and starts again", () => {
  const l = createLimiter();
  let ok = 0;
  for (let i = 0; i < 50; i++) if (l.take(1000 + i)) ok++;
  assert.equal(ok, MAX_PER_WINDOW);
  assert.equal(l.flush(), 30);
  assert.equal(l.flush(), 0);
  assert.equal(l.take(1000 + WINDOW_MS), true);
});

test("a burst sends 20 lines, then one suppressed line when the minute ends", () => {
  const handlers = new Map();
  const win = {
    addEventListener: (k, h) => handlers.set(k, h),
    removeEventListener: (k) => handlers.delete(k),
  };
  const sent = [];
  let fire;
  installErrorLog(win, (l) => sent.push(l), () => 5, { setTimeout: (f) => (fire = f) });
  for (let i = 0; i < 30; i++) handlers.get("error")({ message: "m", error: new Error("boom") });
  handlers.get("error")({ message: "ResizeObserver loop completed with undelivered notifications." });
  assert.equal(sent.length, 20);
  fire();
  assert.equal(sent.length, 21);
  assert.equal(sent[20], "suppressed 10 further errors");
  handlers.get("unhandledrejection")({ reason: "r" });
  // The new minute has not started for the fake clock (still 5 ms).
  assert.equal(sent.length, 21);
});

test("a failing send raises nothing", () => {
  const handlers = new Map();
  installErrorLog({ addEventListener: (k, h) => handlers.set(k, h), removeEventListener() {} }, () => {
    throw new Error("down");
  });
  handlers.get("error")({ message: "m" });
});
