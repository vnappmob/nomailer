/**
 * The hovered row of the message list (card ux-108).
 *
 * The list does not style rows with `:hover`. WebKit updates `:hover` only
 * when the mouse moves, so it went stale in the desktop app: rows recycled by
 * the virtual list kept it when the list scrolled under a resting pointer, and
 * it was not cleared after a pointer drag onto a folder or a cancelled native
 * drag. The list works out the row under the pointer itself, from the layout
 * and the scroll position, whenever the pointer moves, the list scrolls, its
 * rows change or a drag ends, and styles that row.
 */
import type { Item } from "./listLayout";

/** The row whose box holds `y`, in pixels from the top of the list's content; null over a header or outside the rows. */
export function rowAt<R>(items: readonly Item<R>[], y: number): R | null {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const it = items[mid];
    if (it && it.top + it.height <= y) lo = mid + 1;
    else hi = mid;
  }
  const it = items[lo];
  return it && it.kind === "row" && y >= it.top ? it.row : null;
}

export interface HoverInput<R> {
  /** The pointer in window coordinates; null when it is unknown or out of the window. */
  pointer: { x: number; y: number } | null;
  /** The topmost element under the pointer belongs to the list (not a menu or dialog drawn over it). */
  over: boolean;
  /** The list's visible box in window coordinates, without its scroll bar. */
  box: { left: number; top: number; right: number; bottom: number };
  scrollTop: number;
  items: readonly Item<R>[];
  /** Hover is paused: after a list key until the pointer moves, and while rows are dragged. */
  paused: boolean;
}

/** The row the pointer is over, or null. */
export function hoveredRow<R>(h: HoverInput<R>): R | null {
  const p = h.pointer;
  if (h.paused || !h.over || p === null) return null;
  if (p.x < h.box.left || p.x >= h.box.right || p.y < h.box.top || p.y >= h.box.bottom) return null;
  return rowAt(h.items, p.y - h.box.top + h.scrollTop);
}
