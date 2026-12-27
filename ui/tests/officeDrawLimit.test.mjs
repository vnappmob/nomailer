// The limit of what the window of an Office file draws at once, without what keeps texts small before (card ux-142).
import assert from "node:assert/strict";
import { test } from "node:test";
import { Canvas, paint } from "./officePaint.mjs";

/** The turns of the browser, taken by the test. */
let turn = () => {};
let asked = 0;
globalThis.MessageChannel = class {
  port1 = {};
  port2 = { postMessage: () => ((asked += 1), (turn = () => this.port1.onmessage())) };
};
Object.assign(Canvas.prototype, { fill() {}, drawImage() {} });
globalThis.CanvasRenderingContext2D = Canvas;
globalThis.OffscreenCanvas = class {
  constructor(width, height) {
    Object.assign(this, { width, height });
  }
};
const { drawingEnded, installDrawLimit, MOST, resetDrawing } = await import("../office/drawLimit.ts");
let ends = 0;
installDrawLimit(() => (ends += 1));

const FILL = { hAlign: "fill" };
const ALL_ROWS = 1_048_575;
const COSTLY = {
  "a full cell": { text: "i".repeat(8), em: 0, dpr: 0.2, col: 1790, style: FILL, layout: { merges: [{ firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 16_383 }], lastCol: 16_383 } },
  "a full cell in a font of no size": { text: "i".repeat(100), points: -5, em: 0.2, dpr: 0.2, col: 1790, style: FILL, layout: { merges: [{ firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 16_383 }], lastCol: 16_383 } },
  "a filler wider beside another": { text: "0", advance: (t) => (t.length > 1 ? t.length * 0.55 : 0), fill: { at: 1, ch: "\u0eb1" }, col: 1790, layout: { merges: [{ firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 99 }], lastCol: 99 } },
  "a long line": { text: "\u4e2d".repeat(32_000), points: 12, em: 1, dpr: 2 },
  "a long line of no width": { text: "\u200b".repeat(32_000), em: 0, dpr: 2 },
  "many lines in a wide cell": { text: "a ".repeat(16_000), dpr: 2, col: 1790, style: { wrap: true }, layout: { merges: [{ firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 16_383 }], lastCol: 16_383 } },
  "small rows and columns": { text: "x", dpr: 0.2, layout: { defaultRowHeight: 0.75, defaultColWidth: 1 / 7, lastRow: ALL_ROWS, lastCol: 16_383 }, view: { width: 20_000, height: 12_000 } },
  "tall blocks": { text: "x", layout: { merges: Array.from({ length: 2000 }, (_, c) => ({ firstRow: 0, lastRow: ALL_ROWS, firstCol: c, lastCol: c })), lastRow: ALL_ROWS, lastCol: 1999 } },
};

for (const [name, cell] of Object.entries(COSTLY)) {
  test(`${name}: what takes too long is ended`, () => {
    turn();
    resetDrawing();
    ends = 0;
    const start = performance.now();
    assert.throws(() => paint(cell), /too much to draw/);
    const took = performance.now() - start;
    assert.ok(took < 5000, `${took} ms`);
    assert.equal(ends, 1);
    // Nothing is drawn any more, whoever asks and whenever, until a file is opened again.
    turn();
    const again = performance.now();
    for (let n = 0; n < 1000; n++) assert.throws(() => paint({ text: "short" }));
    assert.ok(performance.now() - again < 500);
    assert.equal(ends, 1);
    assert.ok(drawingEnded());
    resetDrawing();
    turn();
    assert.equal(paint({ text: "short" }).drawn, "short");
  });
}

test("what is drawn turn by turn is not added up, and in one turn it is", () => {
  resetDrawing();
  const text = "word ".repeat(2000);
  turn();
  asked = 0;
  for (let n = 0; n < 5000; n++) {
    paint({ text, style: { rotation: 45 } });
    turn();
  }
  assert.equal(asked, 5000);
  assert.throws(() => {
    for (let n = 0; n < 5000; n++) paint({ text, style: { rotation: 45 } });
  });
  assert.ok(MOST > 0);
});

test("short texts are repeated as ever", () => {
  resetDrawing();
  turn();
  assert.equal("ab".repeat(3), "ababab");
  assert.equal("x".repeat(5000).length, 5000);
  assert.throws(() => "x".repeat(-1), RangeError);
});

test("shapes, gradients and layers of pictures count, and ordinary numbers of them stay", () => {
  const canvas = new Canvas(() => 0);
  const layer = new OffscreenCanvas(2200, 1200);
  const inPage = { width: 2200, height: 1200, isConnected: true };
  const picture = { width: 3000, height: 2000, isConnected: false };
  const times = (n, what) => {
    resetDrawing();
    turn();
    for (let i = 0; i < n; i++) what();
  };
  const tooMany = /too much to draw/;
  times(20_000, () => canvas.fill());
  assert.throws(() => times(400_000, () => canvas.fill()), tooMany);
  assert.throws(() => times(400_000, () => canvas.clip()), tooMany);
  for (const from of [layer, inPage]) {
    times(500, () => canvas.drawImage(from, 0, 0));
    assert.throws(() => times(5000, () => canvas.drawImage(from, 0, 0)), tooMany);
  }
  // A picture that is shown many times is no layer.
  times(20_000, () => canvas.drawImage(picture, 0, 0));
  // The borders of a large sheet at its smallest.
  times(720_000, () => canvas.stroke());
  resetDrawing();
});
