// How large the pictures of an Office file say they are, before anything decodes them (card ux-142).
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { decodedAt, pictureSize } from "../office/pictureSize.ts";

const u16 = (n, little) => (little ? [n & 255, n >> 8] : [n >> 8, n & 255]);
const u32 = (n, little) => (little ? [n & 255, (n >> 8) & 255, (n >> 16) & 255, n >>> 24] : [n >>> 24, (n >> 16) & 255, (n >> 8) & 255, n & 255]);
const text = (s) => [...s].map((c) => c.charCodeAt(0));
const bytes = (...parts) => Uint8Array.from([...parts.flat(), ...new Array(40).fill(0)]);
const says = (file, width, height) => assert.deepEqual(pictureSize(file), { width, height });

const png = (w, h) => bytes([137, ...text("PNG"), 13, 10, 26, 10], u32(13), text("IHDR"), u32(w), u32(h));
const frame = (marker, w, h) => [0xff, marker, ...u16(11), 8, ...u16(h), ...u16(w), 1, 0, 0, 0];
const scan = [0xff, 0xda, ...u16(8), 1, 1, 0, 0, 63, 0, 17, 0xff, 0, 0xff, 0xd0, 42];
const jpeg = (...parts) => bytes([0xff, 0xd8], ...parts, scan, [0xff, 0xd9]);
const notes = [0xff, 0xe1, ...u16(302), ...new Array(300).fill(7)];
const tail = new Array(20).fill(0);
const chunk = (kind, ...data) => { const all = data.flat(); return [...text(kind), ...u32(all.length, true), ...all, ...(all.length % 2 ? [0] : [])]; };
const webp = (...chunks) => { const all = chunks.flat(); return bytes([...text("RIFF"), ...u32(all.length + 4, true), ...text("WEBP"), ...all]); };
const u24 = (n) => u32(n, true).slice(0, 3);
const vp8 = (w, h) => chunk("VP8 ", [0, 0, 0, 0x9d, 1, 0x2a], u16(w, true), u16(h, true), tail);
const vp8l = (w, h) => chunk("VP8L", [0x2f], u32((((h - 1) << 14) | (w - 1)) >>> 0, true), tail);
const canvas = (w, h) => chunk("VP8X", u32(0), u24(w - 1), u24(h - 1));
const moving = (w, h, ...inner) => chunk("ANMF", u24(0), u24(0), u24(w - 1), u24(h - 1), u24(100), [0], ...inner);
const gifFrame = (left, top, w, h, flags = 0) => [0x2c, ...[left, top, w, h].flatMap((n) => u16(n, true)), flags, ...new Array(flags & 0x80 ? 3 << ((flags & 7) + 1) : 0).fill(1), 2, 3, 1, 2, 3, 0];
const gif = (w, h, ...parts) => bytes(text("GIF89a"), u16(w, true), u16(h, true), [0, 0, 0], ...parts, [0x3b]);
const entry = (tag, n, kind = 4, little = true) => [...u16(tag, little), ...u16(kind, little), ...u32(1, little), ...(kind === 3 ? [...u16(n, little), 0, 0] : u32(n, little))];
const tiffPage = (little, next, ...entries) => [...u16(entries.length, little), ...entries.flat(), ...u32(next, little)];
const tiff = (little, ...pages) => bytes(text(little ? "II" : "MM"), u16(42, little), u32(8, little), ...pages);
const none = (file) => assert.equal(pictureSize(file), null);

test("every kind that is drawn says its size", () => {
  says(png(30000, 20000), 30000, 20000);
  says(jpeg(frame(0xc0, 640, 480)), 640, 480);
  says(gif(500, 300, gifFrame(0, 0, 500, 300)), 500, 300);
  says(bytes(text("BM"), new Array(12).fill(0), u32(40, true), u32(700, true), u32(-600 >>> 0, true)), 700, 600);
  says(bytes(text("BM"), new Array(12).fill(0), u32(12, true), u16(70, true), u16(60, true)), 70, 60);
  says(webp(canvas(10000, 20000), vp8(9, 9)), 10000, 20000);
  says(webp(vp8(640, 480)), 640, 480);
  says(webp(vp8l(400, 300)), 400, 300);
  for (const little of [true, false]) says(tiff(little, tiffPage(little, 0, entry(256, 800, 4, little), entry(257, 600, 3, little), entry(259, 5, 3, little))), 800, 600);
});

test("a photo says its size after its notes, with whatever follows it", () => {
  says(jpeg(notes, [0xff], frame(0xc0, 4000, 3000), notes), 4000, 3000);
  const parts = [[0xff, 0xc4, ...u16(4), 1, 2], frame(0xc2, 4000, 3000), scan, [0xff, 0xc4, ...u16(4), 1, 2]];
  says(jpeg(notes, ...parts), 4000, 3000);
  // The small picture and the notes of a phone, after the end.
  says(bytes([...jpeg(frame(0xc0, 4000, 3000))].slice(0, -40), [...jpeg(frame(0xc0, 9000, 9000))]), 4000, 3000);
  // Cut short.
  says(bytes([0xff, 0xd8], frame(0xc0, 4000, 3000), scan), 4000, 3000);
});

test("a photo that is not written as it should be is not drawn", () => {
  const photo = frame(0xc0, 4000, 3000);
  for (const odd of [frame(0xc0, 40, 30), frame(0xc3, 40, 30), [0], [0, 0], [0xff, 0, ...u16(4), 0, 0], [0xff, 2, ...u16(4), 0, 0], [0xff, 0xd8], [0xff, 0xd0], [0xff, 0xfe, 0, 1], [0xff, 0xdc, ...u16(4), 9, 9]]) {
    none(jpeg(odd, photo));
    none(jpeg(photo, odd));
  }
  none(jpeg(photo, scan, frame(0xc0, 9000, 8000)));
  none(jpeg());
  none(bytes([0xff, 0xd8], photo, [0xff, 0xd9]));
});

test("the largest picture of a file counts", () => {
  says(tiff(true, tiffPage(true, 38, entry(256, 20), entry(257, 10)), tiffPage(true, 0, entry(256, 900), entry(257, 10))), 900, 10);
  says(tiff(true, tiffPage(true, 0, entry(256, 20), entry(257, 10), entry(322, 512), entry(323, 256))), 512, 256);
  says(gif(100, 50, [0x21, 0xf9, 4, 0, 0, 0, 0, 0], gifFrame(0, 0, 100, 50, 0x81), gifFrame(60, 0, 100, 80)), 160, 80);
  says(webp(canvas(100, 100), vp8(900, 20)), 900, 100);
  says(webp(canvas(100, 100), chunk("ANIM", tail), moving(10, 10, vp8l(20, 700)), moving(300, 10, vp8(5, 5))), 300, 700);
});

test("what does not say its size, or says it twice, is not drawn", () => {
  none(png(0, 100));
  none(bytes(text("<svg width='10' height='10'/>")));
  none(bytes([1, 0, 0, 0], u32(108, true)));
  none(bytes(u32(28), text("ftypavif"), new Array(40).fill(0)));
  none(new Uint8Array(3));
  none(tiff(true, tiffPage(true, 8, entry(256, 9), entry(257, 9))));
  none(tiff(true, tiffPage(true, 0, entry(256, 20), entry(257, 10), entry(256, 900))));
  none(tiff(true, tiffPage(true, 0, entry(256, 20), entry(257, 10), entry(259, 7, 3))));
  none(gif(100, 50));
  none(gif(100, 50, [7], gifFrame(0, 0, 100, 50)));
  none(webp(canvas(100, 100), canvas(900, 900), vp8(9, 9)));
  none(webp(chunk("EXIF", tail), vp8(9, 9)));
  none(webp(canvas(100, 100), moving(10, 10)));
  // What says how clear a frame is holds no size, and does not stand for the frame.
  const clear = chunk("ALPH", tail);
  says(webp(canvas(100, 100), chunk("ANIM", tail), moving(10, 10, vp8(10, 10)), moving(20, 20, clear, vp8(300, 20))), 300, 100);
  none(webp(canvas(100, 100), moving(10, 10, clear)));
  none(webp(clear, vp8(10, 10)));
  none(webp(vp8(640, 480)).slice(0, 45));
  for (const [head, packed] of [[16, 0], [40, 4], [40, 5]]) none(bytes(text("BM"), new Array(12).fill(0), u32(head, true), u32(70, true), u32(60, true), u32(0), u32(packed, true)));
});

test("a picture much larger than what is kept is decoded smaller", () => {
  assert.equal(decodedAt({ width: 4000, height: 2900 }, 6e6), undefined);
  for (const [width, height] of [[8000, 6000], [6000, 8000]]) {
    const at = decodedAt({ width, height }, 6e6).resizeWidth;
    // Also when the photo is stored on its side.
    for (const ratio of [height / width, width / height]) assert.ok(at * at * ratio <= 12e6, `${at}`);
    assert.ok(Math.abs(at * at * (height / width) - 6e6) < 1e4);
  }
  assert.equal(decodedAt({ width: 20000, height: 2000 }, 6e6), undefined);
});

// `ui/office/pictures.ts` takes the place of this global function. An update of the package that
// decodes pictures another way fails here.
test("the package decodes pictures with createImageBitmap", async () => {
  const paint = await readFile(new URL("../node_modules/amba-office-render/dist/paint.js", import.meta.url), "utf8");
  assert.match(paint, /=> createImageBitmap\(new Blob\(/);
});
