/**
 * Contact photos picked in the contact form (card p4-22): scaled down to at
 * most 256 by 256 pixels and encoded in a canvas, so the card stays small
 * (the core refuses a `data:` URI over 256 KiB). PNG stays PNG, which keeps
 * transparency; other types become JPEG. See "Contact photos" in
 * docs/02-architecture.md. The size arithmetic is tested in
 * `ui/tests/smallItems.test.mjs`.
 */

export const PHOTO_SIZE = 256;
export const MAX_PHOTO_URI = 256 * 1024;
export const PHOTO_ACCEPT = "image/png,image/jpeg,image/gif,image/webp";

/** The size an image of `width` by `height` is drawn at to fit in `max` by `max`, never enlarged. */
export function fitWithin(width: number, height: number, max = PHOTO_SIZE): { width: number; height: number } {
  if (width <= 0 || height <= 0) return { width: 0, height: 0 };
  const scale = Math.min(1, max / Math.max(width, height));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

/** The type a photo is encoded as. */
export function encodedType(fileType: string): "image/png" | "image/jpeg" {
  return fileType === "image/png" ? "image/png" : "image/jpeg";
}

/** A `data:` URI for a picked picture, scaled and encoded; rejects with a message for the user. Browser only. */
export async function photoFromFile(file: File): Promise<string> {
  if (!PHOTO_ACCEPT.split(",").includes(file.type)) throw new Error("Choose a PNG, JPEG, GIF or WebP picture.");
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    throw new Error("The picture could not be read. Choose another one.");
  }
  const type = encodedType(file.type);
  for (const max of [PHOTO_SIZE, 192, 128]) {
    const size = fitWithin(bitmap.width, bitmap.height, max);
    const canvas = document.createElement("canvas");
    canvas.width = size.width;
    canvas.height = size.height;
    const context = canvas.getContext("2d");
    if (!context) break;
    context.drawImage(bitmap, 0, 0, size.width, size.height);
    const uri = canvas.toDataURL(type, 0.85);
    if (uri.length <= MAX_PHOTO_URI) {
      bitmap.close();
      return uri;
    }
  }
  bitmap.close();
  throw new Error("The picture is too large. Choose a smaller one.");
}
