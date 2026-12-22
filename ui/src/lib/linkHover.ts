/**
 * Which link of a message frame is under the pointer or focused (card
 * ux-101, D97), for the hover chip.
 * Watching a frame also takes over its link clicks (card ux-102,
 * `frameLinks.ts`).
 *
 * The frame is sandboxed without scripts, and WebKit does not run listeners
 * the page adds to its document, but `allow-same-origin` lets the page read
 * that document, including the `:hover` state and the focused element
 * (checked in a real WKWebView, `apps/desktop/tests/shell.rs`). One timer
 * for every frame of the window reads it while a frame is shown.
 */

import { guardLinks } from "./frameLinks";

/** The link a frame reports: its `href` as written, and where it is in the window. */
export interface HoveredLink {
  href: string;
  rect: { left: number; top: number; right: number; bottom: number };
}

type Report = (link: HoveredLink | null) => void;

const PERIOD_MS = 150;
const frames = new Map<HTMLIFrameElement, { report: Report; last: string | null }>();
let timer: ReturnType<typeof setInterval> | null = null;

/** The link of `frame` that is hovered, or focused while the frame has the focus. */
export function linkIn(frame: HTMLIFrameElement): HoveredLink | null {
  let doc: Document | null = null;
  try {
    doc = frame.contentDocument;
  } catch {
    return null;
  }
  if (!doc) return null;
  let link: Element | null = null;
  if (frame.matches(":hover")) link = doc.querySelector("a[href]:hover, area[href]:hover");
  if (!link && document.activeElement === frame) link = doc.activeElement?.closest("a[href], area[href]") ?? null;
  if (!link) return null;
  const href = link.getAttribute("href") ?? "";
  const box = frame.getBoundingClientRect();
  const r = link.getBoundingClientRect();
  return {
    href,
    rect: { left: box.left + r.left, top: box.top + r.top, right: box.left + r.right, bottom: box.top + r.bottom },
  };
}

function tick(): void {
  if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
  for (const [frame, watch] of frames) {
    // A new `srcdoc` is a new document.
    guardLinks(frame.contentDocument);
    const link = linkIn(frame);
    const key = link ? `${link.href}\n${Math.round(link.rect.left)},${Math.round(link.rect.top)}` : null;
    if (key === watch.last) continue;
    watch.last = key;
    watch.report(link);
  }
}

/** Svelte action: calls `report` when the hovered or focused link of the frame changes, with null when there is none. */
export function linkHover(frame: HTMLIFrameElement, report: Report) {
  frames.set(frame, { report, last: null });
  // As soon as the document is there, and before a click reaches it.
  const guard = () => guardLinks(frame.contentDocument);
  frame.addEventListener("load", guard);
  frame.addEventListener("mouseenter", guard);
  guard();
  timer ??= setInterval(tick, PERIOD_MS);
  return {
    update(next: Report) {
      const watch = frames.get(frame);
      if (watch) watch.report = next;
    },
    destroy() {
      frame.removeEventListener("load", guard);
      frame.removeEventListener("mouseenter", guard);
      const watch = frames.get(frame);
      frames.delete(frame);
      if (watch?.last) watch.report(null);
      if (frames.size === 0 && timer !== null) {
        clearInterval(timer);
        timer = null;
      }
    },
  };
}
