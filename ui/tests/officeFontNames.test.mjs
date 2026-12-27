// The number of fonts the window of an Office file looks for (card ux-142).
import assert from "node:assert/strict";
import { test } from "node:test";

/** Keeps what it is given, as a canvas does. */
class Canvas {
  #font = "10px sans-serif";
  get font() {
    return this.#font;
  }
  set font(font) {
    this.#font = font;
  }
}
globalThis.CanvasRenderingContext2D = Canvas;
const { installFontNames, MOST_NAMES } = await import("../office/fontNames.ts");
installFontNames();

const REST = `"Segoe UI", Arial, sans-serif`;
const given = (font) => {
  const c = new Canvas();
  c.font = font;
  return c.font;
};

test("the fonts of an ordinary file are asked for as they are", () => {
  for (const font of [`14.67px "Calibri", "Carlito", ${REST}`, `italic bold 8px "Times New Roman", ${REST}`, `400 12px "Noto Sans"`, `italic 700 9px "A \\"b\\" c"`, `11px sans-serif`, `12px ${REST}`]) {
    assert.equal(given(font), font);
  }
});

test("past the limit a font that is new is left out, and the others stay", () => {
  for (let i = 0; i < MOST_NAMES; i++) given(`11px "Name ${i}", ${REST}`);
  assert.equal(given(`bold 11px "One more", ${REST}`), `bold 11px ${REST}`);
  assert.equal(given(`bold 11px "One more"`), "bold 11px sans-serif");
  // Another size or style of a name that is known costs nothing much.
  assert.equal(given(`italic 30px "NAME 3", ${REST}`), `italic 30px "NAME 3", ${REST}`);
  assert.equal(given(`14.67px "Calibri", "Carlito", ${REST}`), `14.67px "Calibri", "Carlito", ${REST}`);
  // What a canvas gives back can be put back, and a font without a name of its own has none to look for.
  const c = new Canvas();
  c.font = `11px "Another", ${REST}`;
  const { font } = c;
  c.font = font;
  assert.equal(c.font, `11px ${REST}`);
  assert.equal(given("12px serif"), "12px serif");
});
