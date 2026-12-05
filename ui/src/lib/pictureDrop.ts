/** Pure helpers for pictures dropped on the desktop window (card ux-30). */

/** The picture types the composer accepts, by file extension. */
const PICTURE_TYPES: Readonly<Record<string, string>> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
};

/** The picture type of a dropped path by its extension, or null for any other file. */
export function pictureType(path: string): string | null {
  const dot = path.lastIndexOf(".");
  return dot < 0 ? null : (PICTURE_TYPES[path.slice(dot + 1).toLowerCase()] ?? null);
}

/**
 * The drop position in CSS pixels. The shell reports the webview's own
 * coordinates: points on macOS, which are CSS pixels; on other systems the
 * unit is device pixels (unverified; those builds are previews).
 */
export function dropPoint(position: { x: number; y: number }, mac: boolean, scale: number): { x: number; y: number } {
  const f = mac || scale <= 0 ? 1 : scale;
  return { x: position.x / f, y: position.y / f };
}
