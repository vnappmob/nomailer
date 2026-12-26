/**
 * How large a picture says it is, read from its first bytes, before anything decodes it. Only the
 * kinds that are drawn here are known; null for any other, and for one that does not say.
 */
export interface Size {
  width: number;
  height: number;
}

const larger = (a: Size | null, b: Size): Size => (a && a.width * a.height >= b.width * b.height ? a : b);

function jpeg(v: DataView): Size | null {
  let found: Size | null = null;
  for (let at = 2; at + 4 <= v.byteLength; ) {
    if (v.getUint8(at) !== 0xff) return found;
    const marker = v.getUint8(at + 1);
    if (marker === 0xff) {
      at++;
      continue;
    }
    // The coded picture starts, or the file ends.
    if (marker === 0xda || marker === 0xd9) return found;
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) {
      at += 2;
      continue;
    }
    const frame = marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker);
    if (frame && at + 9 <= v.byteLength) found = larger(found, { width: v.getUint16(at + 7), height: v.getUint16(at + 5) });
    at += 2 + v.getUint16(at + 2);
  }
  return found;
}

/** Every picture of the file counts: which of them is shown is the decoder's choice. */
function tiff(v: DataView, little: boolean): Size | null {
  let found: Size | null = null;
  let at = v.getUint32(4, little);
  for (let n = 0; at && at + 2 <= v.byteLength; n++) {
    if (n === 64) return null;
    const count = v.getUint16(at, little);
    const size: Size = { width: 0, height: 0 };
    let entry = at + 2;
    for (let i = 0; i < count && entry + 12 <= v.byteLength; i++, entry += 12) {
      const tag = v.getUint16(entry, little);
      if (tag !== 256 && tag !== 257) continue;
      const value = v.getUint16(entry + 2, little) === 3 ? v.getUint16(entry + 8, little) : v.getUint32(entry + 8, little);
      size[tag === 256 ? "width" : "height"] = value;
    }
    found = larger(found, size);
    at = entry + 4 <= v.byteLength ? v.getUint32(entry, little) : 0;
  }
  return found;
}

function webp(v: DataView, kind: string): Size | null {
  const u24 = (at: number) => v.getUint16(at, true) | (v.getUint8(at + 2) << 16);
  if (kind === "VP8X") return { width: u24(24) + 1, height: u24(27) + 1 };
  if (kind === "VP8 ") return { width: v.getUint16(26, true) & 0x3fff, height: v.getUint16(28, true) & 0x3fff };
  if (kind !== "VP8L") return null;
  const bits = v.getUint32(21, true);
  return { width: (bits & 0x3fff) + 1, height: ((bits >>> 14) & 0x3fff) + 1 };
}

function bmp(v: DataView): Size | null {
  if (v.getUint32(14, true) === 12) return { width: v.getUint16(18, true), height: v.getUint16(20, true) };
  // A picture of another kind inside says its size elsewhere.
  if ([4, 5].includes(v.getUint32(30, true))) return null;
  return { width: Math.abs(v.getInt32(18, true)), height: Math.abs(v.getInt32(22, true)) };
}

export function pictureSize(bytes: Uint8Array): Size | null {
  if (bytes.length < 30) return null;
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const text = (at: number, n: number) => String.fromCharCode(...bytes.subarray(at, at + n));
  let size: Size | null = null;
  if (text(1, 3) === "PNG" && text(12, 4) === "IHDR") size = { width: v.getUint32(16), height: v.getUint32(20) };
  else if (v.getUint16(0) === 0xffd8) size = jpeg(v);
  else if (text(0, 4) === "GIF8") size = { width: v.getUint16(6, true), height: v.getUint16(8, true) };
  else if (text(0, 4) === "RIFF" && text(8, 4) === "WEBP") size = webp(v, text(12, 4));
  else if (text(0, 4) === "II*\0" || text(0, 4) === "MM\0*") size = tiff(v, text(0, 2) === "II");
  else if (text(0, 2) === "BM" && bytes.length >= 34) size = bmp(v);
  return size && size.width > 0 && size.height > 0 ? size : null;
}
