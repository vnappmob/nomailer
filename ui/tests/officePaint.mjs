// Paints cells with the package's own drawing on a canvas that only counts (card ux-142).
import { LIGHT_PALETTE, MeasureCache, paintFrame, SheetGeometry } from "amba-office-render";

export const COL = 200;
const STYLE = { fontName: "Any", fontSize: 11, bold: false, italic: false, hAlign: "general", vAlign: "bottom", indent: 0, rotation: 0, wrap: false, shrink: false, underline: "none", strike: false, fill: null, fontColor: null, borders: Array(4).fill({ style: "none" }) };

/** A canvas: `advance` says how wide a text is at a size of 1. Texts drawn and measured go through `Canvas.prototype`. */
export class Canvas {
  // As a canvas does, it keeps its font when it is given one that is none.
  #font = "10px sans-serif";
  drawn = [];
  measured = 0;
  longest = 0;
  constructor(advance) {
    this.advance = advance;
  }
  get font() {
    return this.#font;
  }
  set font(font) {
    if (/^(italic )?(bold )?\d+(\.\d+)?(e\+?\d+)?px /.test(font)) this.#font = font;
  }
  measureText(text) {
    this.measured += text.length;
    this.longest = Math.max(this.longest, text.length);
    return { width: this.advance(text) * Number(/([\d.]+)px/.exec(this.#font)[1]) };
  }
  fillText(text, x) {
    this.drawn.push([text, x]);
  }
  createLinearGradient() {
    return { addColorStop() {} };
  }
}
for (const name of ["save", "restore", "beginPath", "rect", "clip", "fillRect", "moveTo", "lineTo", "stroke", "setLineDash", "translate", "rotate", "setTransform", "clearRect"]) Canvas.prototype[name] = () => {};

/** One cell, or as many as `cells` says, on a sheet laid out as `layout` says. */
export function paint({ text, points = 11, em = 0.5, advance = (t) => t.length * em, dpr = 1, fill = null, col = COL, style = {}, layout = {}, view = {} }) {
  const canvas = new Canvas(advance);
  const measure = new MeasureCache(canvas, 50_000, true);
  measure.setDpr(dpr);
  const geo = SheetGeometry.fromLayout({ maxDigitWidth: 7, defaultColWidth: col / 7, defaultRowHeight: 15, cols: [], rows: [], merges: [], frozen: null, showGridLines: false, lastRow: 0, lastCol: 0, ...layout });
  const cell = { row: 0, col: 0, text, fill, value: { kind: "text", value: text }, align: "left", pads: null, color: null };
  const ref = { cell, style: { ...STYLE, fontSize: points, ...style } };
  const source = { loaded: () => true, cellAt: (r, c) => (r || c ? null : ref), forRow: (r, a, b, cb) => r === 0 && a === 0 && cb(ref) };
  paintFrame(canvas, { geo, view: { width: 900, height: 300, scrollLeft: 0, scrollTop: 0, ...view }, dpr, source, measure, palette: LIGHT_PALETTE, showFormulas: false, selection: null, find: null, charts: [] });
  // Without the headers.
  const drawn = canvas.drawn.filter(([t]) => !/^[A-Z0-9]+$/.test(t));
  return { drawn: drawn.map(([t]) => t).join(""), places: drawn, longest: canvas.longest, measured: canvas.measured };
}
