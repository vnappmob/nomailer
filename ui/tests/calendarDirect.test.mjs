// Unit tests for the arithmetic of direct manipulation in the time grid
// (card ux-114). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  columnAt,
  createRange,
  lengthText,
  passedThreshold,
  pixelsToMinutes,
  resizeRange,
  shiftText,
  snap,
} from "../src/calendar/direct.ts";

test("snap rounds to the nearest 15 minutes", () => {
  assert.equal(snap(0), 0);
  assert.equal(snap(7), 0);
  assert.equal(snap(8), 15);
  assert.equal(snap(607), 600);
  assert.equal(snap(683), 690);
});

test("pixels become whole steps, 48 px an hour", () => {
  assert.equal(pixelsToMinutes(12, 48), 15);
  assert.equal(pixelsToMinutes(5, 48), 0);
  assert.equal(pixelsToMinutes(-24, 48), -30);
});

test("a drag on empty time makes a range from the press to the pointer", () => {
  assert.deepEqual(createRange(600, 690), { start: 600, end: 690 });
  assert.deepEqual(createRange(603, 688), { start: 600, end: 690 });
});

test("dragging upward swaps the ends", () => {
  assert.deepEqual(createRange(690, 600), { start: 600, end: 690 });
});

test("a create range is never shorter than 15 minutes", () => {
  assert.deepEqual(createRange(600, 600), { start: 600, end: 615 });
  assert.deepEqual(createRange(600, 604), { start: 600, end: 615 });
});

test("a create range stays inside one day", () => {
  assert.deepEqual(createRange(1395, 2000), { start: 1395, end: 1440 });
  assert.deepEqual(createRange(1435, 1440), { start: 1425, end: 1440 });
  assert.deepEqual(createRange(-30, 30), { start: 0, end: 30 });
});

test("the bottom edge moves the end and keeps 15 minutes", () => {
  assert.deepEqual(resizeRange("bottom", 600, 660, 720), { start: 600, end: 720 });
  assert.deepEqual(resizeRange("bottom", 600, 660, 500), { start: 600, end: 615 });
  assert.deepEqual(resizeRange("bottom", 600, 660, 603), { start: 600, end: 615 });
});

test("the bottom edge never crosses midnight", () => {
  assert.deepEqual(resizeRange("bottom", 1380, 1410, 2000), { start: 1380, end: 1440 });
});

test("the top edge moves the start and keeps 15 minutes", () => {
  assert.deepEqual(resizeRange("top", 600, 660, 570), { start: 570, end: 660 });
  assert.deepEqual(resizeRange("top", 600, 660, 900), { start: 645, end: 660 });
  assert.deepEqual(resizeRange("top", 600, 660, -50), { start: 0, end: 660 });
});

test("columns are found from the pointer and kept in the grid", () => {
  assert.equal(columnAt(0, 500, 5), 0);
  assert.equal(columnAt(250, 500, 5), 2);
  assert.equal(columnAt(499, 500, 5), 4);
  assert.equal(columnAt(900, 500, 5), 4);
  assert.equal(columnAt(-20, 500, 5), 0);
});

test("a press becomes a drag after 4 px", () => {
  assert.equal(passedThreshold(4, 0), false);
  assert.equal(passedThreshold(0, -5), true);
});

test("the labels say how long and how far", () => {
  assert.equal(lengthText(90), "1 h 30 min");
  assert.equal(lengthText(120), "2 h");
  assert.equal(lengthText(45), "45 min");
  assert.equal(shiftText(1, -30), "1 day later, 30 min earlier");
  assert.equal(shiftText(0, 15), "15 min later");
  assert.equal(shiftText(-2, 0), "2 days earlier");
  assert.equal(shiftText(0, 0), "");
});
