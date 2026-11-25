/**
 * Files picked in the event editor (card p4-22): read in the page and sent
 * to the shell in base64 with the editor's fields, which keeps them in the
 * store until the queue uploads them. See "Attachments on events" in
 * docs/02-architecture.md. Tested in `ui/tests/smallItems.test.mjs`.
 */

/** The default largest file, when the shell does not say. */
export const DEFAULT_MAX_ATTACHMENT = 25 * 1024 * 1024;

/** Base64 of bytes, in chunks so a large file does not overflow the call stack. */
export function toBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** A limit in words: "25 MB", "900 KB". */
export function limitText(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  if (mb >= 1) return `${Math.round(mb * 10) / 10} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

/** Why a file cannot be attached, or null when it can. */
export function fileProblem(name: string, size: number, max: number): string | null {
  if (size === 0) return `${name} is empty.`;
  if (size > max) return `${name} is too large to attach. The limit is ${limitText(max)}.`;
  return null;
}
