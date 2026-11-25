// Unit tests for F6 and Shift+F6 between the regions of Mail (ux-06); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { nextRegion, regionKey } from "../src/lib/regions.ts";

const all = [true, true, true, true];

test("F6 goes forward and wraps round; Shift+F6 goes back", () => {
  assert.equal(nextRegion(all, 0, false), 1);
  assert.equal(nextRegion(all, 3, false), 0);
  assert.equal(nextRegion(all, 0, true), 3);
  assert.equal(nextRegion(all, 2, true), 1);
});

test("from outside every region, F6 starts at the first and Shift+F6 at the last", () => {
  assert.equal(nextRegion(all, -1, false), 0);
  assert.equal(nextRegion(all, -1, true), 3);
});

test("hidden regions are skipped", () => {
  const noFolders = [false, true, true, true];
  assert.equal(nextRegion(noFolders, 3, false), 1);
  assert.equal(nextRegion(noFolders, 1, true), 3);
  assert.equal(nextRegion(noFolders, -1, false), 1);
  assert.equal(nextRegion([false, true, false, false], 1, false), 1);
  assert.equal(nextRegion([false, false, false, false], 0, false), -1);
});

test("only F6 and Shift+F6, without other modifiers", () => {
  const k = (over) => ({ key: "F6", shiftKey: false, altKey: false, metaKey: false, ctrlKey: false, ...over });
  assert.equal(regionKey(k({})), "forward");
  assert.equal(regionKey(k({ shiftKey: true })), "back");
  assert.equal(regionKey(k({ metaKey: true })), null);
  assert.equal(regionKey(k({ ctrlKey: true })), null);
  assert.equal(regionKey(k({ key: "F7" })), null);
});
