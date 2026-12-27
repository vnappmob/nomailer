/**
 * The widths of texts in the grid of a workbook (card ux-142, D120).
 *
 * A cell can ask for its text to be repeated until it is full, and the package divides the width of
 * the cell by that of the text, which it adds up from characters rounded to the pixels of the
 * screen. At a small zoom, or in a font with characters of no width, that comes to nothing, however
 * long the text is. Here each character counts for a part of the size of the font at least, less
 * than any text takes that can be read, so a full cell has at most so many characters for its width,
 * at every zoom, on every screen and in every font. The reader counts on the same part
 * (`LEAST` in `apps/desktop/src/office/tile_text.rs`) for what a whole block of cells may repeat.
 *
 * A long text is measured in pieces. The package looks for the places of its characters by measuring
 * all of the line so far with each of them, unless rounding moves one, and for the ends of its lines
 * by adding up a whole line with each word.
 */
import { MeasureCache } from "amba-office-render";

/** The part of the size of its font a character takes at least. */
export const LEAST = 0.1;
/** The smallest size of a font, in pixels: a point, which is also the least the package shrinks to. */
const SMALLEST = 96 / 72;

/** The size of a CSS font in pixels, as the package writes it. One that cannot be read counts as the smallest. */
const sizes = new Map<string, number>();
function sizeOf(font: string): number {
  let size = sizes.get(font);
  if (size === undefined) {
    size = Number(/(?:^|\s)([\d.]+)px\s/.exec(font)?.[1]);
    sizes.set(font, (size = size > SMALLEST ? size : SMALLEST));
  }
  return size;
}

/** Texts up to this long are left to the package. */
const LONG = 256;
/** The length of a piece, or down to half of it. */
const PIECE = 128;
/** What belongs to the character before it, and what joins two. */
const JOINED = /^[\p{M}\u200c\u200d]/u;
const JOINS = /[\u200c\u200d]$/;

/** Where the next piece ends: after a space where there is one, and as far as can be not within a character. */
function pieceEnd(text: string, from: number): number {
  if (text.length - from <= PIECE) return text.length;
  const space = text.lastIndexOf(" ", from + PIECE - 1);
  let end = space >= from + PIECE / 2 ? space + 1 : from + PIECE;
  while (end < text.length && end < from + 2 * PIECE && (JOINED.test(text.slice(end, end + 2)) || JOINS.test(text.slice(end - 1, end)))) end++;
  // The two halves of one character.
  return /^[\udc00-\udfff]/.test(text.slice(end, end + 1)) ? end + 1 : end;
}

type Width = (font: string, text: string) => number;
/** The last long text and the widths up to the end of each of its pieces. A line grows word by word: what it began with is known. */
interface Known {
  of: MeasureCache;
  font: string;
  dpr: number;
  text: string;
  ends: number[];
  widths: number[];
}
let known: Known | null = null;

function pieces(of: MeasureCache, width: Width, font: string, text: string): Known {
  const same = known && known.of === of && known.font === font && known.dpr === of.dpr ? known : null;
  if (same?.text === text) return same;
  const next: Known = { of, font, dpr: of.dpr, text, ends: [], widths: [] };
  if (same && text.startsWith(same.text)) {
    // The end of the last piece was that of the text.
    next.ends = same.ends.slice(0, -1);
    next.widths = same.widths.slice(0, -1);
  }
  let at = next.ends.at(-1) ?? 0;
  let x = next.widths.at(-1) ?? 0;
  while (at < text.length) {
    const end = pieceEnd(text, at);
    x += width.call(of, font, text.slice(at, end));
    next.ends.push((at = end));
    next.widths.push(x);
  }
  return (known = next);
}

export function installTextWidths(): void {
  const { width, runs, clear } = MeasureCache.prototype;
  const plain = (of: MeasureCache, font: string, text: string) =>
    text.length <= LONG ? width.call(of, font, text) : (pieces(of, width, font, text).widths.at(-1) ?? 0);
  MeasureCache.prototype.width = function (font, text) {
    return Math.max(plain(this, font, text), text.length * sizeOf(font) * LEAST);
  };
  MeasureCache.prototype.runs = function (font, text) {
    if (text.length <= LONG) return runs.call(this, font, text);
    const { ends, widths } = pieces(this, width, font, text);
    return ends.flatMap((end, i) => {
      const x = widths[i - 1] ?? 0;
      return runs.call(this, font, text.slice(ends[i - 1] ?? 0, end)).map(([run, dx]): [string, number] => [run, x + dx]);
    });
  };
  // Another font has come: what was measured no longer holds.
  MeasureCache.prototype.clear = function () {
    known = null;
    clear.call(this);
  };
}
