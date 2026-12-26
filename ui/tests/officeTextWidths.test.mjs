// What a cell of a workbook repeats to be full, at every size and on every screen, and how long lines are measured (card ux-142).
import assert from "node:assert/strict";
import { test } from "node:test";
import { installTextWidths, LEAST } from "../office/textWidths.ts";
import { COL, paint } from "./officePaint.mjs";

const FILL = { hAlign: "fill" };
/** What the package alone makes of long lines. */
const LINES = ["Ordinary words of a long note, one after the other. ".repeat(40), "\u0646\u0645\u06cc\u200c\u062e\u0648\u0627\u0647\u0645 ".repeat(200), "\u0e19\u0e49\u0e33".repeat(300), "\u{1f469}\u200d\u{1f4bb} ".repeat(150)];
const EM = (t) => [...t].reduce((w, c) => w + (/[\p{M}\p{Cf}]/u.test(c) ? 0 : 0.43 + (c.codePointAt(0) % 7) / 50), 0);
const long = LINES.map((text) => paint({ text, advance: EM, dpr: 2 }));

test("a full cell has as many characters as there is room for, whatever they measure", () => {
  const before = paint({ text: "=-", points: 11, em: 0.45, dpr: 2, style: FILL });
  const spaced = paint({ text: "$5", points: 11, em: 0.45, dpr: 2, fill: { at: 1, ch: " " } });
  installTextWidths();
  // Ordinary ones stay as they were.
  assert.ok(before.drawn.length > 20);
  assert.deepEqual(paint({ text: "=-", points: 11, em: 0.45, dpr: 2, style: FILL }), before);
  assert.deepEqual(paint({ text: "$5", points: 11, em: 0.45, dpr: 2, fill: { at: 1, ch: " " } }), spaced);

  for (const screen of [1, 1.5, 2, 3])
    for (const zoom of [0.1, 0.11, 0.15, 0.2, 0.25, 0.33, 0.5, 0.75, 1, 1.5, 2, 4])
      for (const points of [1, 6, 8, 11, 24, 72])
        for (const em of [0, 0.005, 0.05, 0.1, 0.18, 0.22, 0.5, 1])
          for (const length of [1, 8, 50, 2000]) {
            const text = "i".repeat(length);
            const most = Math.max(length, COL / (((points * 96) / 72) * LEAST) + 1);
            for (const kind of [{ style: FILL }, { fill: { at: 0, ch: "i" } }]) {
              const { drawn, longest } = paint({ text, points, em, dpr: screen * zoom, ...kind });
              const seen = JSON.stringify({ screen, zoom, points, em, length, kind, drawn: drawn.length, longest, most });
              assert.ok(drawn.length <= most * ("fill" in kind ? 2 : 1) && longest <= most * 2, seen);
            }
          }
});

test("a size that is none counts as one", () => {
  for (const points of [-5, 0.001, 1e25, Infinity, NaN]) {
    const { drawn, longest } = paint({ text: "i".repeat(100), points, em: 0, dpr: 0.2, style: FILL });
    assert.ok(drawn.length <= 2000 && longest <= 2000, JSON.stringify({ points, drawn: drawn.length, longest }));
  }
});

test("a long line is measured about as fast as short ones", () => {
  // Characters whose places need no rounding, and those of no width.
  for (const em of [0.75, 0]) {
    const { drawn, measured } = paint({ text: "\u4e2d".repeat(32_000), points: 12, em, dpr: 2 });
    assert.equal(drawn.length, 32_000);
    assert.ok(measured < 32_000 * 100, String(measured));
  }
  // The characters are where they were, to half a pixel of the screen.
  LINES.forEach((text, i) => {
    const now = paint({ text, advance: EM, dpr: 2 });
    assert.equal(now.drawn, text);
    const place = ({ places }, at) => {
      let from = 0;
      for (const [run, x] of places) {
        if (at < from + run.length) return x + EM(run.slice(0, at - from)) * (11 * 96) / 72;
        from += run.length;
      }
    };
    for (let at = 0; at < text.length; at += 97) assert.ok(Math.abs(place(now, at) - place(long[i], at)) <= 0.51, `${i} at ${at}`);
    // Where no place needs rounding, only the pieces begin a run: none within a character or between joined ones.
    const even = paint({ text, points: 12, advance: (t) => t.length * 0.75, dpr: 2 }).places.map(([run]) => run);
    assert.ok(even.length > 3 && even.length < 40, String(even.length));
    for (const run of even) assert.doesNotMatch(run, /^[\p{M}\u200c\u200d\udc00-\udfff]|[\u200c\u200d\ud800-\udbff]$/u);
  });
});

test("the lines of a wide cell are found word by word without measuring all of them again", () => {
  const start = performance.now();
  const { drawn } = paint({ text: "ab ".repeat(10_000), dpr: 2, col: 1790, style: { wrap: true }, layout: { merges: [{ firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 999 }], lastCol: 999 } });
  assert.equal(drawn.replaceAll(" ", "").length, 20_000);
  assert.ok(performance.now() - start < 1500, String(performance.now() - start));
});
