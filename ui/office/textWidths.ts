/**
 * The least width of a text in the grid of a workbook (card ux-142, D120).
 *
 * A cell can ask for its text to be repeated until it is full, and the package divides the width of
 * the cell by that of the text, which it adds up from characters rounded to the pixels of the
 * screen. At a small zoom, or in a font with characters of no width, that comes to nothing, however
 * long the text is. Here each character counts for a part of the size of the font at least, less
 * than any text takes that can be read, so a full cell has at most so many characters for its width,
 * at every zoom, on every screen and in every font. The reader counts on the same part
 * (`LEAST` in `apps/desktop/src/office/tile_text.rs`) for what a whole block of cells may repeat.
 */
import { MeasureCache } from "amba-office-render";

/** The part of the size of its font a character takes at least. */
export const LEAST = 0.1;

/** The size of a CSS font in pixels, as the package writes it. */
const sizes = new Map<string, number>();
function sizeOf(font: string): number {
  let size = sizes.get(font);
  if (size === undefined) sizes.set(font, (size = Number(/(?:^|\s)([\d.]+)px\s/.exec(font)?.[1]) || 0));
  return size;
}

export function installTextWidths(): void {
  const width = MeasureCache.prototype.width;
  MeasureCache.prototype.width = function (font, text) {
    return Math.max(width.call(this, font, text), text.length * sizeOf(font) * LEAST);
  };
}
