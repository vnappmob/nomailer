/**
 * Attachment preview (card p4-22, D47): which files the viewer shows and
 * how. Images go into an `<img>`, PDF through PDF.js into canvases, text
 * into a `<pre>`; nothing else is previewed. See "Attachment preview" in
 * docs/02-architecture.md. Tested in `ui/tests/smallItems.test.mjs`.
 */

export type PreviewKind = "image" | "pdf" | "text";

const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"];
const IMAGE_EXT: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
};
const TEXT_EXT = ["txt", "csv", "log", "md", "text", "tsv"];

/** The largest text shown, in bytes; longer files are cut with a note. */
export const MAX_TEXT_BYTES = 1024 * 1024;

/** The most PDF pages drawn. */
export const MAX_PDF_PAGES = 300;

function extension(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot < 0 ? "" : name.slice(dot + 1).toLowerCase();
}

function baseType(contentType: string): string {
  return contentType.split(";")[0]?.trim().toLowerCase() ?? "";
}

/**
 * How a file is previewed, from its type and, when the type is generic, its
 * name; null for a file the viewer does not show (HTML among them: it is
 * active content).
 */
export function previewKind(name: string, contentType: string): PreviewKind | null {
  const type = baseType(contentType);
  const ext = extension(name);
  if (type === "text/html" || type === "application/xhtml+xml" || ext === "html" || ext === "htm") return null;
  if (IMAGE_TYPES.includes(type)) return "image";
  if (type === "application/pdf") return "pdf";
  if (type.startsWith("text/")) return "text";
  if (type === "" || type === "application/octet-stream") {
    if (ext in IMAGE_EXT) return "image";
    if (ext === "pdf") return "pdf";
    if (TEXT_EXT.includes(ext)) return "text";
  }
  return null;
}

/** The image type for a `blob:` URL: the stated one, or the one the name gives. */
export function imageType(name: string, contentType: string): string {
  const type = baseType(contentType);
  return IMAGE_TYPES.includes(type) ? type : (IMAGE_EXT[extension(name)] ?? "application/octet-stream");
}

/** Text of a file for the viewer: UTF-8 with replacement, at most {@link MAX_TEXT_BYTES}. */
export function previewText(bytes: Uint8Array): { text: string; cut: boolean } {
  const cut = bytes.length > MAX_TEXT_BYTES;
  const text = new TextDecoder("utf-8", { fatal: false }).decode(cut ? bytes.subarray(0, MAX_TEXT_BYTES) : bytes);
  return { text, cut };
}

/** The neighbour of `index` among previewable positions, for the arrow keys; null at the ends. */
export function neighbour(indexes: readonly number[], index: number, dir: 1 | -1): number | null {
  const at = indexes.indexOf(index);
  if (at < 0) return null;
  return indexes[at + dir] ?? null;
}
