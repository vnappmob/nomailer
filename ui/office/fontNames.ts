/**
 * How many fonts the window looks for (card ux-142, D120).
 *
 * WebKit goes through all the names it was asked for so far with each new one, so the time grows with
 * the square of their number: 500 take about a fifth of a second, 20,000 minutes. After the first
 * ones, a text is drawn without the name of its font, in the ones the packages name after it. That
 * is what a font that is not installed looks like anyway.
 */

/** More than a computer usually has, and than a workbook of a person names. */
export const MOST_NAMES = 500;

/** A CSS font as the packages write it: style and size, the family of the file, and those that stand in for it. */
const FONT = /^([^"]*px )"((?:[^"\\]|\\.)*)"(?:, (.+))?$/s;

const names = new Set<string>();

export function knownFont(font: string): string {
  const [, size, name, others] = FONT.exec(font) ?? [];
  // What the canvas itself gives back has been through here.
  if (size === undefined || name === undefined) return font;
  const key = name.toLowerCase();
  if (names.has(key)) return font;
  if (names.size >= MOST_NAMES) return size + (others ?? "sans-serif");
  names.add(key);
  return font;
}

/** For everything drawn or measured on a canvas in this window. */
export function installFontNames(): void {
  for (const canvas of [globalThis.CanvasRenderingContext2D, globalThis.OffscreenCanvasRenderingContext2D]) {
    const plain = canvas && Object.getOwnPropertyDescriptor(canvas.prototype, "font");
    const set = plain?.set;
    if (!set) continue;
    Object.defineProperty(canvas.prototype, "font", {
      ...plain,
      set(this: unknown, font: string) {
        set.call(this, knownFont(font));
      },
    });
  }
}
