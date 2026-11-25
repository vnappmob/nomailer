// Unit tests for the roving tab stop of toolbars (ux-03); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { rovingIndex } from "../src/lib/roving.ts";

test("arrow keys move along the toolbar's orientation and wrap", () => {
  assert.equal(rovingIndex(4, 0, "ArrowRight", "horizontal"), 1);
  assert.equal(rovingIndex(4, 3, "ArrowRight", "horizontal"), 0);
  assert.equal(rovingIndex(4, 0, "ArrowLeft", "horizontal"), 3);
  assert.equal(rovingIndex(4, 1, "ArrowDown", "vertical"), 2);
  assert.equal(rovingIndex(4, 0, "ArrowUp", "vertical"), 3);
});

test("keys across the orientation do not move", () => {
  assert.equal(rovingIndex(4, 1, "ArrowDown", "horizontal"), null);
  assert.equal(rovingIndex(4, 1, "ArrowRight", "vertical"), null);
  assert.equal(rovingIndex(4, 1, "Enter", "horizontal"), null);
});

test("Home and End go to the ends; an empty toolbar never moves", () => {
  assert.equal(rovingIndex(5, 2, "Home", "horizontal"), 0);
  assert.equal(rovingIndex(5, 2, "End", "vertical"), 4);
  assert.equal(rovingIndex(0, 0, "ArrowRight", "horizontal"), null);
  assert.equal(rovingIndex(3, -1, "ArrowRight", "horizontal"), 1);
});
