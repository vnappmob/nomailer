// How large the pictures of an Office file say they are, before anything decodes them (card ux-142).
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { pictureSize } from "../office/pictureSize.ts";

const u16 = (n, little) => (little ? [n & 255, n >> 8] : [n >> 8, n & 255]);
const u32 = (n, little) => (little ? [n & 255, (n >> 8) & 255, (n >> 16) & 255, n >>> 24] : [n >>> 24, (n >> 16) & 255, (n >> 8) & 255, n & 255]);
const text = (s) => [...s].map((c) => c.charCodeAt(0));
const bytes = (...parts) => Uint8Array.from([...parts.flat(), ...new Array(40).fill(0)]);
const says = (file, width, height) => assert.deepEqual(pictureSize(file), { width, height });

const png = (w, h) => bytes([137, ...text("PNG"), 13, 10, 26, 10], u32(13), text("IHDR"), u32(w), u32(h));
const frame = (marker, w, h) => [0xff, marker, ...u16(11), 8, ...u16(h), ...u16(w), 1, 0, 0, 0];

test("every kind that is drawn says its size", () => {
  says(png(30000, 20000), 30000, 20000);
  says(bytes(text("GIF89a"), u16(500, true), u16(300, true)), 500, 300);
  says(bytes(text("BM"), new Array(12).fill(0), u32(40, true), u32(700, true), u32(-600 >>> 0, true)), 700, 600);
  says(bytes(text("BM"), new Array(12).fill(0), u32(12, true), u16(70, true), u16(60, true)), 70, 60);
  const webp = (kind, ...rest) => bytes(text("RIFF"), u32(0), text("WEBP"), text(kind), u32(0), ...rest);
  says(webp("VP8X", u32(0), [0x0f, 0x27, 0], [0x1f, 0x4e, 0]), 10000, 20000);
  says(webp("VP8 ", [0, 0, 0, 0x9d, 1, 0x2a], u16(640, true), u16(480, true)), 640, 480);
  says(webp("VP8L", [0x2f], u32(((299 << 14) | 399) >>> 0, true)), 400, 300);
  const entry = (tag, n, little) => [...u16(tag, little), ...u16(4, little), ...u32(1, little), ...u32(n, little)];
  for (const little of [true, false]) {
    says(bytes(text(little ? "II" : "MM"), u16(42, little), u32(8, little), u16(2, little), entry(256, 800, little), entry(257, 600, little)), 800, 600);
  }
});

test("a photo says its size after its notes, and the larger of two counts", () => {
  const notes = [0xff, 0xe1, ...u16(302), ...new Array(300).fill(7)];
  says(bytes([0xff, 0xd8], notes, frame(0xc0, 4000, 3000)), 4000, 3000);
  says(bytes([0xff, 0xd8], frame(0xc2, 40, 30), frame(0xc0, 9000, 8000), [0xff, 0xda]), 9000, 8000);
});

test("a second picture in the same file counts too", () => {
  const entry = (tag, n) => [...u16(tag, true), ...u16(3, true), ...u32(1, true), ...u16(n, true), 0, 0];
  const page = (w, next) => [...u16(2, true), ...entry(256, w), ...entry(257, 10), ...u32(next, true)];
  says(bytes(text("II"), u16(42, true), u32(8, true), page(20, 38), page(900, 0)), 900, 10);
});

test("what does not say its size is not drawn", () => {
  const none = (file) => assert.equal(pictureSize(file), null);
  none(png(0, 100));
  none(bytes([0xff, 0xd8, 0xff, 0xda]));
  none(bytes(text("<svg width='10' height='10'/>")));
  none(bytes([1, 0, 0, 0], u32(108, true)));
  none(bytes(text("II"), u16(42, true), u32(8, true), u16(0, true), u32(8, true)));
  none(new Uint8Array(3));
});

// `ui/office/pictures.ts` takes the place of this global function. An update of the package that
// decodes pictures another way fails here.
test("the package decodes pictures with createImageBitmap", async () => {
  const paint = await readFile(new URL("../node_modules/amba-office-render/dist/paint.js", import.meta.url), "utf8");
  assert.match(paint, /=> createImageBitmap\(new Blob\(/);
});
