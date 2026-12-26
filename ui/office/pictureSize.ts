/**
 * How large a picture says it is, read before anything decodes it. Never less than what the decoder
 * makes of it: decoders forgive much that a format does not allow, and each in its own way, so a
 * file that is not written as its format says gives null, as one of any other kind does. Null is
 * not drawn. Where a file names several sizes, the largest counts.
 */
export interface Size {
  width: number;
  height: number;
}

const larger = (a: Size | null, b: Size): Size => (a && a.width * a.height >= b.width * b.height ? a : b);
const around = (a: Size, b: Size): Size => ({ width: Math.max(a.width, b.width), height: Math.max(a.height, b.height) });

/** One frame, whose size stands before the coded picture, and no other one up to the end. */
function jpeg(v: DataView, bytes: Uint8Array): Size | null {
  let found: Size | null = null;
  let coded = false;
  for (let at = 2; at + 4 <= v.byteLength; ) {
    if (v.getUint8(at) !== 0xff) {
      if (!coded) return null;
      // On to the next marker of the coded picture.
      at = bytes.indexOf(0xff, at);
      if (at < 0) break;
      continue;
    }
    const marker = v.getUint8(at + 1);
    if (marker === 0xff) {
      at++;
      continue;
    }
    if (marker === 0xd9) break;
    if (coded && (marker === 0 || (marker >= 0xd0 && marker <= 0xd7))) {
      at += 2;
      continue;
    }
    const length = v.getUint16(at + 2);
    if (marker < 0xc0 || (marker >= 0xd0 && marker <= 0xd8) || length < 2) return null;
    if (marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) {
      if (found || coded || length < 8 || at + 9 > v.byteLength) return null;
      found = { width: v.getUint16(at + 7), height: v.getUint16(at + 5) };
    }
    // The number of lines, said after the picture.
    if (marker === 0xdc) return null;
    if (marker === 0xda) {
      if (!found) return null;
      coded = true;
    }
    at += 2 + length;
  }
  return coded ? found : null;
}

/** Every picture of the file counts: which of them is shown is the decoder's choice. */
function tiff(v: DataView, little: boolean): Size | null {
  let found: Size | null = null;
  let at = v.getUint32(4, little);
  for (let n = 0; at; n++) {
    if (n === 64 || at + 2 > v.byteLength) return null;
    const count = v.getUint16(at, little);
    let entry = at + 2;
    if (entry + count * 12 + 4 > v.byteLength) return null;
    // The size of the picture and that of its tiles, which may be larger.
    const said = new Map<number, number>();
    for (let i = 0; i < count; i++, entry += 12) {
      const tag = v.getUint16(entry, little);
      if (![256, 257, 259, 322, 323].includes(tag)) continue;
      const kind = v.getUint16(entry + 2, little);
      if (said.has(tag) || ![3, 4].includes(kind) || v.getUint32(entry + 4, little) !== 1) return null;
      said.set(tag, kind === 3 ? v.getUint16(entry + 8, little) : v.getUint32(entry + 8, little));
    }
    // Packed as a picture of another kind, which has a size of its own.
    if (![1, 2, 3, 4, 5, 8, 32773, 32946].includes(said.get(259) ?? 1)) return null;
    const [width, height] = [said.get(256), said.get(257)];
    if (!width || !height) return null;
    found = larger(found, around({ width, height }, { width: said.get(322) ?? 0, height: said.get(323) ?? 0 }));
    at = v.getUint32(entry, little);
  }
  return found;
}

const name = (v: DataView, at: number) => String.fromCharCode(...[0, 1, 2, 3].map((i) => v.getUint8(at + i)));

/** The canvas and every picture on it, down to those in the frames of a moving one. */
function webp(v: DataView, from: number, to: number, inFrame = false): Size | null {
  const u24 = (at: number) => v.getUint16(at, true) | (v.getUint8(at + 2) << 16);
  let found: Size | null = null;
  for (let at = from; at < to; ) {
    if (at + 8 > to) return null;
    const kind = name(v, at);
    const length = v.getUint32(at + 4, true);
    const data = at + 8;
    if (data + length > to) return null;
    let size: Size | null = null;
    if (kind === "VP8X" && !inFrame) {
      if (found || length < 10) return null;
      size = { width: u24(data + 4) + 1, height: u24(data + 7) + 1 };
    } else if (kind === "VP8 ") {
      if (length < 10 || v.getUint8(data) & 1 || v.getUint16(data + 3) !== 0x9d01 || v.getUint8(data + 5) !== 0x2a) return null;
      size = { width: v.getUint16(data + 6, true) & 0x3fff, height: v.getUint16(data + 8, true) & 0x3fff };
    } else if (kind === "VP8L") {
      if (length < 5 || v.getUint8(data) !== 0x2f) return null;
      const bits = v.getUint32(data + 1, true);
      size = { width: (bits & 0x3fff) + 1, height: ((bits >>> 14) & 0x3fff) + 1 };
    } else if (kind === "ANMF") {
      if (inFrame || !found || length < 16) return null;
      const inner = webp(v, data + 16, data + length, true);
      if (!inner) return null;
      size = around(inner, { width: u24(data + 6) + 1, height: u24(data + 9) + 1 });
    }
    if (size) found = found ? around(found, size) : size;
    // A picture has nothing before it but what says how it is written, or how clear a frame is.
    else if (!found && !(inFrame && kind === "ALPH")) return null;
    at = data + length + (length & 1);
  }
  return found;
}

function bmp(v: DataView): Size | null {
  const head = v.getUint32(14, true);
  if (head === 12) return { width: v.getUint16(18, true), height: v.getUint16(20, true) };
  // Of the kinds with a longer head, those that hold the picture itself and not one of another kind.
  if (![40, 52, 56, 108, 124].includes(head) || ![0, 1, 2, 3, 6].includes(v.getUint32(30, true))) return null;
  return { width: Math.abs(v.getInt32(18, true)), height: Math.abs(v.getInt32(22, true)) };
}

/** The screen of the file and every frame, which may reach beyond it. */
function gif(v: DataView): Size | null {
  let size: Size = { width: v.getUint16(6, true), height: v.getUint16(8, true) };
  const colours = (flags: number) => (flags & 0x80 ? 3 << ((flags & 7) + 1) : 0);
  let at = 13 + colours(v.getUint8(10));
  let frames = 0;
  while (at < v.byteLength) {
    const kind = v.getUint8(at);
    if (kind === 0x3b) break;
    if (kind === 0x21) at += 2;
    else if (kind === 0x2c && at + 10 <= v.byteLength) {
      const [left, top, width, height] = [1, 3, 5, 7].map((i) => v.getUint16(at + i, true));
      size = around(size, { width: left + width, height: top + height });
      frames++;
      at += 11 + colours(v.getUint8(at + 9));
    } else return null;
    // The blocks of data, up to an empty one.
    for (let length = -1; length !== 0; at += 1 + length) {
      // Files are often cut short in their last frame.
      if (at >= v.byteLength) return frames ? size : null;
      length = v.getUint8(at);
    }
  }
  return frames ? size : null;
}

export function pictureSize(bytes: Uint8Array): Size | null {
  if (bytes.length < 34) return null;
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const begins = (...with_: number[]) => with_.every((b, i) => bytes[i] === b);
  const kind = name(v, 0);
  let size: Size | null = null;
  if (begins(137, 80, 78, 71, 13, 10, 26, 10)) {
    if (v.getUint32(8) === 13 && name(v, 12) === "IHDR") size = { width: v.getUint32(16), height: v.getUint32(20) };
  } else if (begins(0xff, 0xd8)) size = jpeg(v, bytes);
  else if (kind === "GIF8") size = gif(v);
  else if (kind === "RIFF" && name(v, 8) === "WEBP") {
    const end = 8 + v.getUint32(4, true);
    size = end <= bytes.length ? webp(v, 12, end) : null;
  } else if (kind === "II*\0" || kind === "MM\0*") size = tiff(v, kind === "II*\0");
  else if (begins(0x42, 0x4d)) size = bmp(v);
  return size && size.width > 0 && size.height > 0 ? size : null;
}

/**
 * How a picture of this size is decoded of which `kept` pixels stay: one much larger gets smaller
 * at once, so that its full size is held only once. A photo may be stored on its side, and then the
 * size is too; one that is long and narrow would come out larger than it is, and stays as it is.
 */
export function decodedAt({ width, height }: Size, kept: number): ImageBitmapOptions | undefined {
  const px = width * height;
  if (px < kept * 2 || width > height * 2 || height > width * 2) return undefined;
  return { resizeWidth: Math.round(width * Math.sqrt(kept / px)), resizeQuality: "high" };
}
