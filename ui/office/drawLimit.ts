/**
 * How much the window draws at once (card ux-142, D120).
 *
 * The page has one thread, and nothing in it can interrupt a drawing that takes too long. The reader
 * and the page keep what a file asks for small where they know of it; this is for the rest of what
 * is drawn, and the shell ends a page that is busy with anything else (`apps/desktop/src/office/watch.rs`).
 * The texts measured and drawn, the texts made by repeating others, the cells looked at, the shapes
 * and the layers of see-through pictures are counted until the browser has its turn again. A drawing that comes to more than the largest files do is
 * ended, and the window says that the file is too large. From then on every drawing ends where it
 * begins: no code of the packages that catches the error, or draws again later, can go on.
 */
import { MeasureCache, SheetGeometry } from "amba-office-render";

/** What the drawings of a frame may cost, in characters measured (docs/02-architecture.md, "Limits after reading"). */
export const MOST = 25_000_000;
/** Of a call to the canvas, whatever its text, and of a width that is asked for. */
const CALL = 12;
const KEPT = 1;
/** Of a place of the grid that is looked at, of a row of a block of cells, and of a character made by repeating a text. */
const PLACE = 1;
const ROW = 0.2;
const MADE = 0.25;
/** Of an area filled or cut out, whatever its shape, and of a picture. A gradient is made of many. */
const SHAPE = 120;
/** Of a line, and of a pixel of a layer: a see-through picture is drawn on one of the size of the whole drawing. */
const LINE = 4;
const LAYER = 0.006;

let spent = 0;
let counting = false;
let ended = false;
let onEnd = () => {};
let turn: MessageChannel | null = null;

export function spend(cost: number): void {
  if (!ended) {
    spent += cost;
    if (!counting) {
      counting = true;
      turn?.port2.postMessage(null);
    }
    // Not a number is more than any.
    if (spent <= MOST) return;
    ended = true;
    onEnd();
  }
  throw new Error("too much to draw at once");
}

export const drawingEnded = (): boolean => ended;

/** Another file, or the same once more. */
export function resetDrawing(): void {
  spent = 0;
  ended = false;
}

/** Counts before each call of a method of a class. */
function count<K extends string, A extends unknown[]>(of: { prototype: Record<K, (...args: A) => unknown> }, name: K, cost: (...args: A) => number): void {
  const plain = of.prototype[name];
  if (!plain) return;
  of.prototype[name] = function (this: unknown, ...args: A) {
    spend(cost(...args));
    return plain.apply(this, args);
  };
}

export function installDrawLimit(ended: () => void): void {
  onEnd = ended;
  // Its message comes after what the browser is doing now: all the drawings of a frame count as one.
  turn = new MessageChannel();
  turn.port1.onmessage = () => {
    spent = 0;
    counting = false;
  };
  const drawn = (text: string) => CALL + text.length;
  const Layer = globalThis.OffscreenCanvas;
  // The packages draw layers alone from these two; a picture is kept on a canvas outside the page.
  const layer = (from: { width: number; height: number; isConnected?: boolean }) => (Layer && from instanceof Layer) || from.isConnected === true;
  const picture = (from: { width: number; height: number }) => SHAPE + (layer(from) ? from.width * from.height * LAYER : 0);
  for (const canvas of [globalThis.CanvasRenderingContext2D, globalThis.OffscreenCanvasRenderingContext2D]) {
    if (!canvas) continue;
    for (const name of ["measureText", "fillText", "strokeText"] as const) count(canvas as never, name, drawn);
    for (const name of ["fill", "clip"] as const) count(canvas as never, name, () => SHAPE);
    count(canvas as never, "stroke", () => LINE);
    count(canvas as never, "drawImage", picture);
  }
  const kept = (_font: string, text: string) => KEPT + text.length;
  for (const name of ["width", "excelWidth", "runs"] as const) count(MeasureCache as never, name, kept);
  // The page has no other use of texts this long, and the packages make every one of theirs so.
  const repeat = String.prototype.repeat;
  String.prototype.repeat = function (times) {
    const length = this.length * times;
    if (length > 1024) spend(length * MADE);
    return repeat.call(this, times);
  };
  // The grid looks at every place it shows, and at every row of a block of cells that shows a part.
  const { fromLayout } = SheetGeometry;
  SheetGeometry.fromLayout = (layout, headers) => {
    for (const m of layout.merges) spend((m.lastRow - m.firstRow + 1) * ROW);
    return fromLayout.call(SheetGeometry, layout, headers);
  };
  const { regions, mergesIn } = SheetGeometry.prototype;
  SheetGeometry.prototype.regions = function (view) {
    const all = regions.call(this, view);
    for (const r of all) spend((r.r1 - r.r0 + 1) * (r.c1 - r.c0 + 1) * PLACE);
    return all;
  };
  SheetGeometry.prototype.mergesIn = function (...rect) {
    const all = mergesIn.apply(this, rect);
    for (const m of all) spend((m.lastRow - m.firstRow + 1) * ROW);
    return all;
  };
}
