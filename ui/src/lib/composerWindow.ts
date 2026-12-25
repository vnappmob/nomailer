import type { ComposerOpen } from "../bridge";

/**
 * Small pure helpers of the composer window and of images added to a draft
 * (card p2-21); see "Composer window" in docs/06-design-system.md.
 */

/** Image types the composer adds through the draft-attachment path, and the file extension each gets. */
const IMAGE_EXTENSIONS: Readonly<Record<string, string>> = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
};

/** The draft a composer window was opened for (`?window=composer&draft=7`), or null. */
export function draftIdFromSearch(search: string): number | null {
  const raw = new URLSearchParams(search).get("draft");
  if (raw === null || !/^[0-9]{1,15}$/.test(raw)) return null;
  const id = Number(raw);
  return id > 0 ? id : null;
}

/** What the composer window opens with (cards ux-120 and ux-141). */
export function openFromSearch(search: string): ComposerOpen | undefined {
  const open = new URLSearchParams(search).get("open");
  return open === "template" || open === "address" ? open : undefined;
}

/**
 * The title of the window: the subject, or "New message" while there is none.
 * A reply or forward (a draft with a quote) is titled "Re: <original
 * subject>" or "Fwd: <original subject>"; the composer window passes the
 * subject the draft was opened with, so the title keeps saying what the
 * window answers while the subject is edited (ux-03, G5).
 */
export function windowTitle(subject: string, hasQuote = false): string {
  const heading = replyHeading(subject, hasQuote);
  if (heading) return `${heading.verb === "Forwarding" ? "Fwd" : "Re"}: ${heading.subject}`;
  const text = subject.trim();
  return text === "" ? "New message" : text;
}

/** True for the image types that can be pasted or inserted. SVG is left out: it can carry script. */
/**
 * True for JPEG XL content, bare or in its container. Some files hold it
 * under a `.jpg` name (card ux-139): macOS shows them, many recipients cannot.
 */
export function isJpegXl(bytes: Uint8Array): boolean {
  const starts = (head: number[]) => head.every((b, i) => bytes[i] === b);
  return starts([0xff, 0x0a]) || starts([0, 0, 0, 0x0c, 0x4a, 0x58, 0x4c, 0x20, 0x0d, 0x0a, 0x87, 0x0a]);
}

export function isSupportedImage(type: string): boolean {
  return Object.hasOwn(IMAGE_EXTENSIONS, type.toLowerCase());
}

/**
 * The name an image gets as an attachment. A pasted image has no useful name
 * (`image.png` on every paste), so it is numbered; an inserted file keeps its
 * own name with the extension that matches its type.
 */
export function imageName(type: string, original: string | null, taken: string[]): string | null {
  const extension = IMAGE_EXTENSIONS[type.toLowerCase()];
  if (extension === undefined) return null;
  const lower = new Set(taken.map((n) => n.toLowerCase()));
  const own = (original ?? "").trim();
  const stem = own !== "" && !/^image\.[a-z]+$/i.test(own) ? own.replace(/\.[^.]*$/, "") : "image";
  let candidate = `${stem}.${extension}`;
  for (let n = 2; lower.has(candidate.toLowerCase()); n += 1) candidate = `${stem}-${n}.${extension}`;
  return candidate;
}

/** The image files of a paste or a drop, in order. */
export function imageFiles(items: Iterable<{ kind: string; type: string; getAsFile(): File | null }>): File[] {
  const found: File[] = [];
  for (const item of items) {
    if (item.kind !== "file" || !isSupportedImage(item.type)) continue;
    const file = item.getAsFile();
    if (file) found.push(file);
  }
  return found;
}

/** An attachment being added (an image read from the clipboard or a file, on its way to the store). */
export interface Pending {
  key: number;
  name: string;
  size: number;
  /** `adding` until the shell stored it; `failed` keeps the reason. */
  state: "adding" | "failed";
  error?: string;
}

export function startPending(list: Pending[], key: number, name: string, size: number): Pending[] {
  return [...list, { key, name, size, state: "adding" }];
}

export function failPending(list: Pending[], key: number, error: string): Pending[] {
  return list.map((p) => (p.key === key ? { ...p, state: "failed", error } : p));
}

export function finishPending(list: Pending[], key: number): Pending[] {
  return list.filter((p) => p.key !== key);
}

/** The line over an inline reply or forward ("Replying to …", ux-02 F22). */
export interface ReplyHeading {
  verb: "Replying to" | "Forwarding";
  subject: string;
}

/**
 * The heading of a composer that quotes a message, from the subject the core
 * gave the draft ("Re: …", "Fwd: …"), or null for a new message. The original
 * subject is the draft's without its reply or forward prefixes.
 */
export function replyHeading(subject: string, hasQuote: boolean): ReplyHeading | null {
  if (!hasQuote) return null;
  const forward = /^\s*(fwd?|fw)\s*:/i.test(subject);
  const original = subject.replace(/^(\s*(re|aw|sv|fwd?|fw)\s*:\s*)+/i, "").trim();
  return { verb: forward ? "Forwarding" : "Replying to", subject: original === "" ? "(no subject)" : original };
}
