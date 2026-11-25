/**
 * The only image sources the main window shows (D48). The app's policy lets
 * `https:` images through, because message frames inherit it and Show images
 * needs them there; the main window itself must never load a remote image,
 * which could tell a sender that a message or a contact was looked at. Every
 * `<img src>` outside a message frame goes through this guard.
 */
export function safeImageSrc(src: string | null | undefined): string | null {
  if (typeof src !== "string") return null;
  const s = src.trim();
  const lower = s.slice(0, 11).toLowerCase();
  if (lower.startsWith("data:image/") || lower.startsWith("blob:")) return s;
  return null;
}
