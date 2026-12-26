import assert from "node:assert/strict";
import { test } from "node:test";
import { placeInFile } from "../office/cellLinks.ts";
import { clampZoom, countText, nextZoom, placeText } from "../office/view.ts";

test("a place in a workbook, as its links name it", () => {
  assert.deepEqual(placeInFile("Rates!B3"), { sheet: "Rates", row: 2, col: 1 });
  assert.deepEqual(placeInFile("#'Q3 plan'!$AA$10:AB12"), { sheet: "Q3 plan", row: 9, col: 26 });
  assert.deepEqual(placeInFile("'It''s'!A1"), { sheet: "It's", row: 0, col: 0 });
  assert.deepEqual(placeInFile("C7"), { sheet: null, row: 6, col: 2 });
  assert.equal(placeInFile("Rates_2027"), null);
  assert.equal(placeInFile("A0"), null);
});

test("the zoom steps, from any size and within its ends", () => {
  assert.equal(nextZoom(100, 1), 110);
  assert.equal(nextZoom(100, -1), 90);
  // From a size that follows the window to the next step, never past it.
  assert.ok(nextZoom(65, 1) > 65 && nextZoom(65, 1) <= 75);
  assert.ok(nextZoom(65, -1) < 65 && nextZoom(65, -1) >= 50);
  assert.equal(nextZoom(400, 1), 400);
  assert.equal(nextZoom(10, -1), 10);
  assert.equal(clampZoom(5000), 400);
  assert.equal(clampZoom(1), 10);
});

test("what Find counts", () => {
  const find = { query: "a", hits: 5, index: 1, more: false, busy: false };
  assert.equal(countText(find), "2 of 5");
  assert.equal(countText({ ...find, more: true }), "2 of 5+");
  assert.equal(countText({ ...find, hits: 0 }), "No matches");
  assert.equal(countText({ ...find, hits: 0, busy: true }), "");
  assert.equal(countText({ ...find, query: " ", hits: 0 }), "");
});

test("the place in a file, and that a file shown in part has more", () => {
  assert.equal(placeText("Page", 0, 4, false), "Page 1 of 4");
  assert.equal(placeText("Slide", 1, 2000, true), "Slide 2 of 2000+");
  assert.equal(placeText("Page", 0, 0, false), "");
});
