/**
 * Pure helpers of the composer's formatting and pictures (card p4-18). See
 * "P4: mail rendering fidelity" in docs/02-architecture.md and "Composer
 * window" in docs/06-design-system.md. No editor or DOM here, so the helpers
 * run under the Node test runner.
 */

/** Picture types the core's allow-list keeps. */
export const SIGNATURE_IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"] as const;

const DATA_IMAGE = /data:image\/(?:png|jpeg|gif|webp);base64,([A-Za-z0-9+/=\s]*)/gi;

/** The decoded size of a base64 payload, without decoding it. */
export function base64Bytes(payload: string): number {
  const clean = payload.replace(/[\s=]/g, "");
  return Math.floor((clean.length * 3) / 4);
}

/** The decoded sizes of the `data:` pictures in some HTML. */
export function pictureSizes(html: string): number[] {
  return Array.from(html.matchAll(DATA_IMAGE), (m) => base64Bytes(m[1] ?? ""));
}

/** Outlook's standard text colours, so text looks the same to people who use another client. */
export const TEXT_COLOURS: ReadonlyArray<{ name: string; value: string }> = [
  { name: "Black", value: "#000000" },
  { name: "Dark red", value: "#c00000" },
  { name: "Red", value: "#ff0000" },
  { name: "Orange", value: "#ffc000" },
  { name: "Yellow", value: "#ffff00" },
  { name: "Light green", value: "#92d050" },
  { name: "Green", value: "#00b050" },
  { name: "Light blue", value: "#00b0f0" },
  { name: "Blue", value: "#0070c0" },
  { name: "Dark blue", value: "#002060" },
  { name: "Purple", value: "#7030a0" },
];

/** Largest picture placed in a message body, decoded; the core's `MAX_BODY_PICTURE_BYTES`. */
export const MAX_BODY_PICTURE_BYTES = 5 * 1024 * 1024;
/** All pictures of one body together; the core's `MAX_BODY_PICTURES_TOTAL`. */
export const MAX_BODY_PICTURES_TOTAL = 20 * 1024 * 1024;

/** One step of indent; the core keeps `margin-left` from 0 to 400 px. */
export const INDENT_STEP_PX = 40;
const MAX_INDENT = 400 / INDENT_STEP_PX;

export type Alignment = "left" | "center" | "right" | "justify";

/** An indent level within what the core keeps. */
export function clampIndent(level: number): number {
  if (!Number.isFinite(level)) return 0;
  return Math.max(0, Math.min(MAX_INDENT, Math.trunc(level)));
}

/** Fonts of the toolbar; `null` (System font) removes the font. Each falls back to a generic family. */
export const FONT_FAMILIES: ReadonlyArray<{ label: string; value: string | null }> = [
  { label: "System font", value: null },
  { label: "Arial", value: "Arial, Helvetica, sans-serif" },
  { label: "Calibri", value: "Calibri, Carlito, sans-serif" },
  { label: "Georgia", value: "Georgia, serif" },
  { label: "Times New Roman", value: "'Times New Roman', Times, serif" },
  { label: "Verdana", value: "Verdana, Geneva, sans-serif" },
  { label: "Courier New", value: "'Courier New', Courier, monospace" },
];

/** The toolbar entry for a font value, matched on its first name; `null` when none fits. */
export function fontLabel(value: string | null | undefined): string | null {
  if (!value) return null;
  const first = (s: string) => s.split(",")[0]?.trim().replace(/^['"]|['"]$/g, "").toLowerCase() ?? "";
  return FONT_FAMILIES.find((f) => f.value !== null && first(f.value) === first(value))?.value ?? null;
}

/** Outlook's highlight colours. Colours of the user's text, so they do not follow the theme. */
export const HIGHLIGHT_COLOURS: ReadonlyArray<{ name: string; value: string }> = [
  { name: "Yellow", value: "#ffff00" },
  { name: "Bright green", value: "#00ff00" },
  { name: "Turquoise", value: "#00ffff" },
  { name: "Pink", value: "#ff00ff" },
  { name: "Blue", value: "#0000ff" },
  { name: "Red", value: "#ff0000" },
  { name: "Dark blue", value: "#000080" },
  { name: "Teal", value: "#008080" },
  { name: "Green", value: "#008000" },
  { name: "Violet", value: "#800080" },
  { name: "Dark red", value: "#800000" },
  { name: "Dark yellow", value: "#808000" },
  { name: "Gray", value: "#808080" },
  { name: "Light gray", value: "#c0c0c0" },
  { name: "Black", value: "#000000" },
];

/**
 * The bars under the Text colour and Highlight buttons until the user picks a
 * colour: Outlook's defaults, Dark red and Yellow (card ux-125).
 */
export const TEXT_COLOUR_INITIAL = "#c00000";
export const HIGHLIGHT_INITIAL = "#ffff00";

/** Why a picture of `bytes` and `type` cannot go into a body that holds `html`, or null. */
export function bodyPictureProblem(html: string, type: string, bytes: number): string | null {
  if (!(SIGNATURE_IMAGE_TYPES as readonly string[]).includes(type.toLowerCase())) {
    return "Only PNG, JPEG, GIF and WebP pictures can be placed in a message. Use Attach for other files.";
  }
  const used = pictureSizes(html).reduce((a, b) => a + b, 0);
  if (bytes > MAX_BODY_PICTURE_BYTES || used + bytes > MAX_BODY_PICTURES_TOTAL) {
    return `A picture in a message can be at most ${MAX_BODY_PICTURE_BYTES / 1024 / 1024} MB, and all its pictures together ${MAX_BODY_PICTURES_TOTAL / 1024 / 1024} MB. Use a smaller picture.`;
  }
  return null;
}

// ---- font size in points (card ux-94) --------------------------------------------

/** Outlook's font sizes, in points. */
export const FONT_SIZES_PT: ReadonlyArray<number> = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36];
/** The size text without a size has; choosing it removes the size. */
export const DEFAULT_SIZE_PT = 11;

/** A CSS size (`14pt`, `18.67px`) in points, rounded to half a point; null for anything else. */
export function sizeInPoints(value: string | null | undefined): number | null {
  const m = /^\s*(\d+(?:\.\d+)?)\s*(pt|px)\s*$/i.exec(value ?? "");
  if (!m) return null;
  const n = Number(m[1]) * (m[2]!.toLowerCase() === "px" ? 0.75 : 1);
  return Number.isFinite(n) && n > 0 ? Math.round(n * 2) / 2 : null;
}

/**
 * The size select's entries: Outlook's list, plus the size at the cursor (or
 * the default size, for text with none) when it is not in the list.
 */
export function sizeOptions(current: string | null | undefined, fallback: number = DEFAULT_SIZE_PT): number[] {
  const pt = sizeInPoints(current) ?? fallback;
  if (FONT_SIZES_PT.includes(pt)) return [...FONT_SIZES_PT];
  return [...FONT_SIZES_PT, pt].sort((a, b) => a - b);
}

/**
 * The size select's value for the text at the cursor: its size in points, or
 * `fallback`, the message's default size (card ux-93), for text with none.
 */
export function sizeValue(current: string | null | undefined, fallback: number = DEFAULT_SIZE_PT): number {
  return sizeInPoints(current) ?? fallback;
}

/** The style to set when a size is chosen: null (no size of its own) for the message's default size. */
export function sizeStyle(pt: number, fallback: number = DEFAULT_SIZE_PT): string | null {
  return pt === fallback ? null : `${pt}pt`;
}

// ---- picture size (card ux-94) ---------------------------------------------------

/** Width and height in pixels. */
export interface PictureSize {
  width: number;
  height: number;
}

/** The editor and the core keep picture sizes from 1 to 2000 px. */
const MAX_PICTURE_PX = 2000;

export type PicturePreset = "small" | "medium" | "large" | "fit" | "original";

export const PICTURE_PRESETS: ReadonlyArray<{ id: PicturePreset; label: string; share?: number }> = [
  { id: "small", label: "Small", share: 0.25 },
  { id: "medium", label: "Medium", share: 0.5 },
  { id: "large", label: "Large", share: 0.75 },
  { id: "fit", label: "Fit to message width" },
  { id: "original", label: "Original size" },
];

/** `width` scaled from the natural size with its proportions, both within 1–2000 px. */
export function scaledTo(natural: PictureSize, width: number): PictureSize {
  if (natural.width <= 0 || natural.height <= 0) return { width: 1, height: 1 };
  const ratio = natural.height / natural.width;
  // The longer side limits the scale, so neither goes past the maximum.
  let w = Math.max(1, Math.min(MAX_PICTURE_PX, Math.round(width)));
  if (Math.round(w * ratio) > MAX_PICTURE_PX) w = Math.floor(MAX_PICTURE_PX / ratio);
  w = Math.max(1, w);
  return { width: w, height: Math.max(1, Math.min(MAX_PICTURE_PX, Math.round(w * ratio))) };
}

/** The size a preset gives a picture of `natural` size in an editor `fitWidth` pixels wide. */
export function presetSize(preset: PicturePreset, natural: PictureSize, fitWidth: number): PictureSize {
  const share = PICTURE_PRESETS.find((p) => p.id === preset)?.share;
  if (share !== undefined) return scaledTo(natural, natural.width * share);
  if (preset === "fit") return scaledTo(natural, Math.min(natural.width, Math.max(1, fitWidth)));
  return scaledTo(natural, natural.width);
}

/** The preset a shown size matches, if any (for the check mark in Size's menu). */
export function matchingPreset(shown: PictureSize, natural: PictureSize, fitWidth: number): PicturePreset | null {
  // Original first: a picture narrower than the editor is also "fit".
  for (const p of [...PICTURE_PRESETS].sort((a, b) => Number(b.id === "original") - Number(a.id === "original"))) {
    const s = presetSize(p.id, natural, fitWidth);
    if (Math.abs(s.width - shown.width) <= 1 && Math.abs(s.height - shown.height) <= 1) return p.id;
  }
  return null;
}

/** The eight handles: corners and edges, named by compass direction. */
export type Handle = "nw" | "n" | "ne" | "w" | "e" | "sw" | "s" | "se";
export const HANDLES: ReadonlyArray<Handle> = ["nw", "n", "ne", "w", "e", "sw", "s", "se"];

/**
 * The size after dragging `handle` by (dx, dy) pixels from `start`, keeping
 * the proportions of `natural`: a corner follows the larger of the two moves,
 * an edge its own axis. Dragging away from the picture makes it larger.
 */
export function dragSize(handle: Handle, start: PictureSize, natural: PictureSize, dx: number, dy: number): PictureSize {
  const sx = handle.includes("e") ? 1 : handle.includes("w") ? -1 : 0;
  const sy = handle.includes("s") ? 1 : handle.includes("n") ? -1 : 0;
  const ratio = natural.width > 0 ? natural.height / natural.width : 1;
  const byX = start.width + sx * dx;
  const byY = (start.height + sy * dy) / (ratio || 1);
  let width: number;
  if (sx !== 0 && sy !== 0) width = Math.abs(byX - start.width) >= Math.abs(byY - start.width) ? byX : byY;
  else if (sx !== 0) width = byX;
  else width = byY;
  return scaledTo(natural, width);
}

/** The label in the picture's corner: "640 × 360 · 50%". */
export function pictureLabel(shown: PictureSize, natural: PictureSize): string {
  const share = natural.width > 0 ? Math.round((shown.width / natural.width) * 100) : 100;
  return `${shown.width} × ${shown.height} · ${share}%`;
}
