// Unit tests for the composer's font sizes in points and the picture size helpers (card ux-94, D93).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  dragSize,
  FONT_SIZES_PT,
  HIGHLIGHT_COLOURS,
  HIGHLIGHT_INITIAL,
  matchingPreset,
  pictureLabel,
  presetSize,
  scaledTo,
  sizeInPoints,
  sizeOptions,
  sizeStyle,
  sizeValue,
  TEXT_COLOUR_INITIAL,
  TEXT_COLOURS,
} from "../src/composerFormat.ts";

test("font sizes are Outlook's points from 8 to 36, 11 meaning no size", () => {
  assert.equal(FONT_SIZES_PT[0], 8);
  assert.equal(FONT_SIZES_PT.at(-1), 36);
  assert.equal(sizeValue(null), 11);
  assert.equal(sizeValue("14pt"), 14);
  assert.equal(sizeStyle(11), null);
  assert.equal(sizeStyle(18), "18pt");
});

test("a size from pasted text is shown in points, as its own entry when not in the list", () => {
  assert.equal(sizeInPoints("16px"), 12);
  assert.equal(sizeInPoints("18.67px"), 14);
  assert.equal(sizeInPoints("13.5pt"), 13.5);
  assert.equal(sizeInPoints("large"), null);
  assert.deepEqual(sizeOptions("14pt"), [...FONT_SIZES_PT]);
  assert.ok(sizeOptions("13.5pt").includes(13.5));
  assert.equal(sizeOptions("13.5pt").indexOf(13.5), sizeOptions("13.5pt").indexOf(14) - 1);
});

const natural = { width: 1280, height: 720 };

test("presets scale the original with its proportions", () => {
  assert.deepEqual(presetSize("small", natural, 700), { width: 320, height: 180 });
  assert.deepEqual(presetSize("medium", natural, 700), { width: 640, height: 360 });
  assert.deepEqual(presetSize("large", natural, 700), { width: 960, height: 540 });
  assert.deepEqual(presetSize("fit", natural, 700), { width: 700, height: 394 });
  assert.deepEqual(presetSize("original", natural, 700), natural);
  // Fit never enlarges a small picture.
  assert.deepEqual(presetSize("fit", { width: 300, height: 200 }, 700), { width: 300, height: 200 });
  assert.equal(matchingPreset({ width: 640, height: 360 }, natural, 700), "medium");
  assert.equal(matchingPreset({ width: 500, height: 281 }, natural, 700), null);
});

test("sizes stay within the 1 to 2000 px the core keeps", () => {
  assert.deepEqual(scaledTo({ width: 4000, height: 1000 }, 4000), { width: 2000, height: 500 });
  assert.deepEqual(scaledTo({ width: 1000, height: 4000 }, 1000), { width: 500, height: 2000 });
  assert.deepEqual(scaledTo(natural, -50), { width: 1, height: 1 });
});

test("dragging a handle keeps the proportions", () => {
  const start = { width: 640, height: 360 };
  assert.deepEqual(dragSize("se", start, natural, 160, 0), { width: 800, height: 450 });
  assert.deepEqual(dragSize("e", start, natural, -320, 99), { width: 320, height: 180 });
  assert.deepEqual(dragSize("w", start, natural, -160, 0), { width: 800, height: 450 });
  assert.deepEqual(dragSize("s", start, natural, 0, 90), { width: 800, height: 450 });
  assert.deepEqual(dragSize("nw", start, natural, 10, 90), { width: 480, height: 270 });
});

test("the corner label gives the size and its share of the original", () => {
  assert.equal(pictureLabel({ width: 640, height: 360 }, natural), "640 × 360 · 50%");
});

test("size helpers follow the message's default size (ux-93)", () => {
  assert.equal(sizeValue(null, 14), 14);
  assert.equal(sizeValue("10pt", 14), 10);
  assert.equal(sizeStyle(14, 14), null);
  assert.equal(sizeStyle(11, 14), "11pt");
  assert.ok(sizeOptions(null, 13).includes(13));
});

test("the colour buttons start with Outlook's Dark red and Yellow, from their own palettes (ux-125)", () => {
  assert.equal(TEXT_COLOURS.find((c) => c.value === TEXT_COLOUR_INITIAL)?.name, "Dark red");
  assert.equal(HIGHLIGHT_COLOURS.find((c) => c.value === HIGHLIGHT_INITIAL)?.name, "Yellow");
});
