// What a cell of a workbook repeats to be full, at every size and on every screen (card ux-142).
import assert from "node:assert/strict";
import { test } from "node:test";
import { LIGHT_PALETTE, MeasureCache, paintFrame, SheetGeometry } from "amba-office-render";
import { installTextWidths, LEAST } from "../office/textWidths.ts";

const COL = 200;
/** Paints one cell and says what was measured and drawn of it. */
function paint({ text, points, em, dpr, fill = null, hAlign = "fill" }) {
  const drawn = [];
  let longest = 0;
  const calls = {
    font: "",
    measureText(t) {
      longest = Math.max(longest, t.length);
      return { width: t.length * em * Number(/([\d.]+)px/.exec(this.font)[1]) };
    },
    fillText: (t) => drawn.push(t),
    createLinearGradient: () => ({ addColorStop() {} }),
  };
  const ctx = new Proxy(calls, { get: (o, k) => (k in o ? o[k] : () => {}), set: (o, k, v) => ((o[k] = v), true) });
  const measure = new MeasureCache(ctx, 50_000, true);
  measure.setDpr(dpr);
  const geo = SheetGeometry.fromLayout({ rowCount: 1, colCount: 1, maxDigitWidth: 7, defaultColWidth: COL / 7, defaultRowHeight: 15, cols: [], rows: [], merges: [], frozen: null, showGridLines: false, lastRow: 0, lastCol: 0 });
  const style = { fontName: "Any", fontSize: points, bold: false, italic: false, hAlign, vAlign: "bottom", indent: 0, rotation: 0, wrap: false, shrink: false, underline: "none", strike: false, fill: null, fontColor: null, borders: Array(4).fill({ style: "none" }) };
  const cell = { row: 0, col: 0, text, fill, value: { kind: "text", value: text }, align: "left", pads: null, color: null };
  const ref = { cell, style };
  const source = { loaded: () => true, cellAt: (r, c) => (r || c ? null : ref), forRow: (r, a, b, cb) => r === 0 && a === 0 && cb(ref) };
  paintFrame(ctx, { geo, view: { width: 900, height: 300, scrollLeft: 0, scrollTop: 0 }, dpr, source, measure, palette: LIGHT_PALETTE, showFormulas: false, selection: null, find: null, charts: [] });
  // Without the headers.
  return { drawn: drawn.filter((t) => !/^[A-Z0-9]+$/.test(t)).join(""), longest };
}

test("a full cell has as many characters as there is room for, whatever they measure", () => {
  const before = paint({ text: "=-", points: 11, em: 0.45, dpr: 2 });
  const spaced = paint({ text: "$5", points: 11, em: 0.45, dpr: 2, fill: { at: 1, ch: " " }, hAlign: "general" });
  installTextWidths();
  // Ordinary ones stay as they were.
  assert.ok(before.drawn.length > 20);
  assert.deepEqual(paint({ text: "=-", points: 11, em: 0.45, dpr: 2 }), before);
  assert.deepEqual(paint({ text: "$5", points: 11, em: 0.45, dpr: 2, fill: { at: 1, ch: " " }, hAlign: "general" }), spaced);

  for (const screen of [1, 1.5, 2, 3])
    for (const zoom of [0.1, 0.11, 0.15, 0.2, 0.25, 0.33, 0.5, 0.75, 1, 1.5, 2, 4])
      for (const points of [1, 6, 8, 11, 24, 72])
        for (const em of [0, 0.005, 0.05, 0.1, 0.18, 0.22, 0.5, 1])
          for (const length of [1, 8, 50, 2000]) {
            const text = "i".repeat(length);
            const most = Math.max(length, COL / (((points * 96) / 72) * LEAST) + 1);
            for (const kind of [{}, { fill: { at: 0, ch: "i" }, hAlign: "general" }]) {
              const { drawn, longest } = paint({ text, points, em, dpr: screen * zoom, ...kind });
              const seen = JSON.stringify({ screen, zoom, points, em, length, kind, drawn: drawn.length, longest, most });
              assert.ok(drawn.length <= most * ("fill" in kind ? 2 : 1) && longest <= most * 2, seen);
            }
          }
});
