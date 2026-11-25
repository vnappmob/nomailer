/**
 * Pure helpers of signatures with pictures (card p2-sig-01): the size limits,
 * reading pictures into `data:` URLs, importing an Outlook signature file and
 * choosing the signature a draft gets. See "P2: signatures with HTML and
 * images" in docs/02-architecture.md. No editor or DOM here, so the helpers
 * run under the Node test runner.
 */

import type { Identity, ReplySignature, ReplySignatureMode } from "../bridge/types";

/** Largest picture, decoded; the core's `MAX_INLINE_IMAGE_BYTES`. */
export const MAX_INLINE_IMAGE_BYTES = 256 * 1024;
/** All pictures of one signature together; the core's `MAX_SIGNATURE_IMAGES_BYTES`. */
export const MAX_SIGNATURE_IMAGES_BYTES = 512 * 1024;

/** Picture types a signature may hold, as the core's allow-list. */
export const SIGNATURE_IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"] as const;

const DATA_IMAGE = /data:image\/(?:png|jpeg|gif|webp);base64,([A-Za-z0-9+/=\s]*)/gi;

/** Font sizes of the toolbar; "Normal" removes the size. */
export const FONT_SIZES: ReadonlyArray<{ label: string; value: string | null }> = [
  { label: "Small", value: "10pt" },
  { label: "Normal", value: null },
  { label: "Large", value: "14pt" },
  { label: "Larger", value: "18pt" },
  { label: "Huge", value: "24pt" },
];

/** Outlook's standard text colours, so a signature looks the same to people who use it. */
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

/** The decoded size of a base64 payload, without decoding it. */
export function base64Bytes(payload: string): number {
  const clean = payload.replace(/[\s=]/g, "");
  return Math.floor((clean.length * 3) / 4);
}

/** The decoded sizes of the `data:` pictures in some HTML. */
export function pictureSizes(html: string): number[] {
  return Array.from(html.matchAll(DATA_IMAGE), (m) => base64Bytes(m[1] ?? ""));
}

/** Why a picture of `bytes` and `type` cannot join a signature that holds `html`, or null. */
export function pictureProblem(html: string, type: string, bytes: number): string | null {
  if (!(SIGNATURE_IMAGE_TYPES as readonly string[]).includes(type.toLowerCase())) {
    return "Only PNG, JPEG, GIF and WebP pictures can go into a signature.";
  }
  const used = pictureSizes(html).reduce((a, b) => a + b, 0);
  if (bytes > MAX_INLINE_IMAGE_BYTES || used + bytes > MAX_SIGNATURE_IMAGES_BYTES) {
    return `A picture in a signature can be at most ${MAX_INLINE_IMAGE_BYTES / 1024} KB, and all its pictures together ${MAX_SIGNATURE_IMAGES_BYTES / 1024} KB. Use a smaller picture.`;
  }
  return null;
}

/** A `data:` URL of some bytes. */
export function dataUrl(type: string, bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return `data:${type.toLowerCase()};base64,${btoa(binary)}`;
}

/** The picture type of a file name, for files the browser gives no type. */
export function imageTypeOf(name: string, type: string): string {
  if (type) return type.toLowerCase();
  const ext = name.toLowerCase().split(".").pop() ?? "";
  return (
    { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp" } as Record<
      string,
      string
    >
  )[ext] ?? "";
}

/**
 * Decodes an HTML file with the charset its `<meta>` declares (Outlook writes
 * `windows-1252` in some versions), else as UTF-8. An unknown label falls back
 * to UTF-8.
 */
export function decodeHtmlFile(bytes: Uint8Array): string {
  const head = new TextDecoder("latin1").decode(bytes.subarray(0, 2048));
  const label = /<meta[^>]+charset\s*=\s*["']?\s*([A-Za-z0-9_.:-]+)/i.exec(head)?.[1];
  if (label) {
    try {
      return new TextDecoder(label).decode(bytes);
    } catch {
      // An unknown label: read it as UTF-8 below.
    }
  }
  return new TextDecoder("utf-8").decode(bytes);
}

/** The file name at the end of a relative path such as `Sig_files/image001.png`. */
function baseName(src: string): string {
  let name = src.split(/[\\/]/).pop() ?? "";
  try {
    name = decodeURIComponent(name);
  } catch {
    // Keep the name as written.
  }
  return name.split(/[?#]/)[0]!.toLowerCase();
}

export interface ImportedSignature {
  /** The HTML for the editor; the core sanitizes it again on save. */
  html: string;
  /** Pictures that pointed to a file that was not chosen. */
  missing: number;
  /** Remote pictures, dropped without being fetched (invariant 7). */
  remote: number;
}

/**
 * Prepares an Outlook signature file (`<name>.htm`) for the editor: each
 * picture with a relative path gets the chosen picture of the same file name
 * as a `data:` URL; every other picture is removed, remote ones included, so
 * nothing is fetched. Conditional comments and VML (Outlook's second copy of
 * each picture) go too. `pictures` maps lower-case file names to `data:` URLs.
 */
export function importOutlookSignature(html: string, pictures: ReadonlyMap<string, string>): ImportedSignature {
  let missing = 0;
  let remote = 0;
  const body = /<body[^>]*>([\s\S]*)<\/body>/i.exec(html)?.[1] ?? html;
  const cleaned = body
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/<!\[if[^\]]*\]>|<!\[endif\]>/gi, "")
    .replace(/<v:[\s\S]*?<\/v:[a-z]+>/gi, "")
    .replace(/<\/?[ovw]:[^>]*>/gi, "")
    .replace(/<(script|style|xml)[\s\S]*?<\/\1>/gi, "");
  const out = cleaned.replace(/<img\b[^>]*>/gi, (tag) => {
    const src = /\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i.exec(tag);
    const value = (src?.[1] ?? src?.[2] ?? src?.[3] ?? "").trim();
    if (/^[a-z][a-z0-9+.-]*:/i.test(value) || value.startsWith("//")) {
      if (/^data:image\/(png|jpeg|gif|webp);base64,/i.test(value)) return tag;
      remote += 1;
      return "";
    }
    const picture = pictures.get(baseName(value));
    if (!picture) {
      missing += 1;
      return "";
    }
    const alt = /\salt\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(tag);
    const width = /\swidth\s*=\s*["']?(\d+)/i.exec(tag)?.[1];
    const height = /\sheight\s*=\s*["']?(\d+)/i.exec(tag)?.[1];
    const altText = (alt?.[1] ?? alt?.[2] ?? "").replace(/"/g, "&quot;");
    return `<img src="${picture}" alt="${altText}"${width ? ` width="${width}"` : ""}${height ? ` height="${height}"` : ""}>`;
  });
  return { html: out.trim(), missing, remote };
}

/**
 * The reply choice of an identity. One that was never saved follows the old
 * per-installation setting "Add signature to: new messages only".
 */
export function replyModeOf(identity: Identity | undefined, legacyNewOnly: boolean): ReplySignatureMode {
  return identity?.replySignature?.mode ?? (legacyNewOnly ? "none" : "same");
}

/** The signature HTML a draft gets: the new-message one, or the reply choice for a reply or forward. */
export function signatureFor(identity: Identity | undefined, isReply: boolean, legacyNewOnly: boolean): string {
  if (!identity) return "";
  if (!isReply) return identity.htmlSignature;
  switch (replyModeOf(identity, legacyNewOnly)) {
    case "same":
      return identity.htmlSignature;
    case "none":
      return "";
    case "own":
      return identity.replySignature?.html ?? "";
  }
}

/** What the signatures dialog saves for one identity. */
export interface SignatureChange {
  html: string;
  reply: ReplySignature;
}

/** The reply choice to save. */
export function replySignature(mode: ReplySignatureMode, html: string): ReplySignature {
  return { mode, html: mode === "own" ? html : "" };
}
