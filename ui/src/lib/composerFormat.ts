/**
 * Pure helpers of the composer's formatting and pictures (card p4-18). See
 * "P4: mail rendering fidelity" in docs/02-architecture.md and "Composer
 * window" in docs/06-design-system.md. No editor or DOM here, so the helpers
 * run under the Node test runner.
 */

import { pictureSizes, SIGNATURE_IMAGE_TYPES } from "./signatureContent.ts";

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
