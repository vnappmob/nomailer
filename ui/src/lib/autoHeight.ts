// A message frame as tall as its document (ux-03, T1), so a conversation
// scrolls as one pane instead of a box per message. The frame is sandboxed
// with `allow-same-origin` and without `allow-scripts` (decision D36): no
// script runs in it, and the parent may read the document's height. The
// parent watches the document with its own ResizeObserver, which also sees
// images that arrive late and reflow when the pane is resized. See
// "Conversation view: one scroll" in docs/02-architecture.md.

import { fitPictures, restorePictures, type Fitted } from "./fitPictures";

/** The height before the document has loaded. */
export const FRAME_START_HEIGHT = 120;

/**
 * The tallest a frame grows. A document whose height follows the frame's
 * (`height: 150vh`) would otherwise grow without end; past this it scrolls
 * inside its frame, as every frame did before.
 */
export const FRAME_MAX_HEIGHT = 30000;

/** The document's height in CSS pixels; 0 when it cannot be read. */
export function documentHeight(doc: Document | null): number {
  const root = doc?.documentElement;
  if (!root) return 0;
  // offsetHeight shrinks when the content does (scrollHeight never drops
  // below the frame's own height); the body's scrollHeight catches content
  // that overflows its box.
  return Math.ceil(Math.max(root.offsetHeight, doc.body ? doc.body.scrollHeight : 0));
}

/**
 * The height of the frame's sideways scroll bar when it takes room (a
 * classic scroll bar, "Show scroll bars: Always" on macOS); 0 for overlay
 * scroll bars and when the message fits. Added to the frame's height so the
 * bar does not cover the message's last line.
 */
export function sidewaysBarHeight(doc: Document | null): number {
  const root = doc?.documentElement;
  const view = doc?.defaultView;
  if (!root || !view) return 0;
  return Math.max(0, Math.ceil(view.innerHeight - root.clientHeight));
}

/**
 * Svelte action for a sandboxed `srcdoc` frame: follows its document's
 * height; `onresize` runs after each change, for the view to keep its place.
 */
export function autoHeight(frame: HTMLIFrameElement, onresize?: () => void) {
  let after = onresize;
  let observer: ResizeObserver | null = null;
  const fitted: Fitted = new Map();
  let width = 0;
  frame.style.height = `${FRAME_START_HEIGHT}px`;

  function measure() {
    const doc = frame.contentDocument;
    if (doc) {
      // Pictures follow the pane: at another width they are fitted anew.
      if (doc.documentElement.clientWidth !== width) restorePictures(fitted);
      width = doc.documentElement.clientWidth;
      fitPictures(doc, fitted);
    }
    const full = documentHeight(doc) + sidewaysBarHeight(doc);
    const h = Math.min(full, FRAME_MAX_HEIGHT);
    if (doc && full > FRAME_MAX_HEIGHT) doc.documentElement.style.overflowY = "auto";
    if (h > 0 && frame.style.height !== `${h}px`) {
      frame.style.height = `${h}px`;
      after?.();
    }
  }

  function loaded() {
    observer?.disconnect();
    fitted.clear();
    const doc = frame.contentDocument;
    if (!doc) return; // A frame without `allow-same-origin` keeps its start height.
    // The frame never scrolls vertically. A message still wider than the
    // pane after the frame style's wrapping rules and the fitting of its
    // pictures (a fixed-width table) scrolls sideways inside its frame, with a scroll bar
    // only when it is wider (ux-75). Neither sets `overscroll-behavior`, so a
    // vertical wheel over the frame still scrolls the pane.
    doc.documentElement.style.overflowY = "hidden";
    doc.documentElement.style.overflowX = "auto";
    observer = new ResizeObserver(measure);
    observer.observe(doc.documentElement);
    measure();
  }

  frame.addEventListener("load", loaded);
  return {
    update(next?: () => void) {
      after = next;
    },
    destroy() {
      frame.removeEventListener("load", loaded);
      observer?.disconnect();
    },
  };
}
