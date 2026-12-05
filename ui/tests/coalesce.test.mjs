// Unit tests for the coalescing of queue-change signals (card p2-37).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { coalesce } from "../src/lib/coalesce.ts";

test("a burst of signals runs the task once more after the first run", async () => {
  let runs = 0;
  let release;
  const run = coalesce(async () => {
    runs += 1;
    await new Promise((r) => (release = r));
  });
  run();
  run();
  run();
  assert.equal(runs, 1);
  release();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(runs, 2);
  release();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(runs, 2);
});

test("a failed run does not stop later signals", async () => {
  let runs = 0;
  const run = coalesce(async () => {
    runs += 1;
    throw new Error("store");
  });
  run();
  await new Promise((r) => setTimeout(r, 0));
  run();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(runs, 2);
});
