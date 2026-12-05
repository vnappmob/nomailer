/**
 * Text zoom of the reading pane and the composer (card p4-22): a per-device
 * percentage kept with the appearance preferences (`textZoom` in
 * `lib/prefs.ts`). See "Text zoom" in docs/02-architecture.md. Tested in
 * `ui/tests/smallItems.test.mjs`.
 */

/** The steps Cmd/Ctrl + and - move through, and the Settings choices. */
export const ZOOM_STEPS: readonly number[] = [80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200];

export const DEFAULT_ZOOM = 100;

/** A stored zoom; anything that is not one of the steps is 100. */
export function parseZoom(raw: string | null): number {
  const n = raw === null ? Number.NaN : Number(raw);
  return ZOOM_STEPS.includes(n) ? n : DEFAULT_ZOOM;
}

/** The next step up (1), down (-1), or back to 100 (0). */
export function zoomStep(current: number, dir: 1 | -1 | 0): number {
  if (dir === 0) return DEFAULT_ZOOM;
  const at = ZOOM_STEPS.indexOf(current);
  const index = at < 0 ? ZOOM_STEPS.indexOf(DEFAULT_ZOOM) : at;
  return ZOOM_STEPS[Math.max(0, Math.min(ZOOM_STEPS.length - 1, index + dir))] ?? DEFAULT_ZOOM;
}

interface KeyLike {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
}

/**
 * What a key press asks of the zoom: Cmd/Ctrl with `+` (or `=`), `-` or `0`;
 * null for anything else. On a Mac only Cmd counts: Ctrl+= and Ctrl+0 are
 * Outlook for Mac's reminder and Mark complete keys (card ux-22).
 */
export function zoomKey(e: KeyLike, mac = false): 1 | -1 | 0 | null {
  if (mac ? !e.metaKey || e.ctrlKey : !(e.metaKey || e.ctrlKey) || e.altKey) return null;
  if (e.altKey) return null;
  if (e.key === "+" || e.key === "=") return 1;
  if (e.key === "-" || e.key === "_") return -1;
  if (e.key === "0") return 0;
  return null;
}

/**
 * A message document with the zoom applied: a style block setting `zoom` on
 * its root, placed before `</head>` so it comes after the frame's own style.
 * The document's policy already admits inline styles; nothing else changes.
 */
export function withZoom(html: string, percent: number): string {
  if (percent === DEFAULT_ZOOM || !ZOOM_STEPS.includes(percent)) return html;
  const style = `<style>html{zoom:${percent / 100}}</style>`;
  const head = html.search(/<\/head>/i);
  return head < 0 ? style + html : html.slice(0, head) + style + html.slice(head);
}

/** "120%" for the zoom menu and Settings. */
export function zoomLabel(percent: number): string {
  return `${percent}%`;
}
