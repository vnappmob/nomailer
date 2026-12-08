/**
 * Press and drag to select in the message list (card ux-109).
 *
 * A press on a row that moves {@link GESTURE_THRESHOLD} pixels becomes one of
 * two gestures, decided once: mostly vertical selects the range from the
 * pressed row to the row under the pointer; otherwise the message is dragged
 * onto a folder as before (`rowDrag.ts`). While the range is dragged the
 * selection itself is not changed: the list shows the live range, the
 * reading pane stays, and Escape simply drops the range. On release the
 * range becomes the selection.
 *
 * Pure, so the rules are tested in Node.js; `MessageList.svelte` follows the
 * pointer and `App.svelte` applies the results.
 */

import type { Item } from "./listLayout";
import type { Selection } from "./mailview";
import { DRAG_THRESHOLD } from "./rowDrag.ts";

/** Pixels the pointer must move from the press before the gesture is decided. */
export const GESTURE_THRESHOLD = DRAG_THRESHOLD;

/** Height of the band at the top and bottom edges of the list that scrolls it while a range is dragged. */
export const SCROLL_BAND = 40;
/** Pixels per frame at the inner edge of the band. */
export const SCROLL_MIN = 2;
/** Pixels per frame when the pointer is {@link SCROLL_BAND} pixels or more outside the list. */
export const SCROLL_MAX = 20;

export type Gesture = "none" | "select" | "move";

/**
 * What a press has become after the pointer moved `dx`, `dy` from it:
 * nothing yet within the threshold (a click stays a click), then "select"
 * when the move is mostly vertical and "move" (a drag onto a folder) when it
 * is mostly horizontal or exactly diagonal.
 */
export function classifyGesture(dx: number, dy: number, threshold = GESTURE_THRESHOLD): Gesture {
  if (Math.hypot(dx, dy) < threshold) return "none";
  return Math.abs(dy) > Math.abs(dx) ? "select" : "move";
}

/**
 * The row a dragged range ends on, for a point `y` pixels from the top of the
 * list's content. Above the rows it is the first row, below them the last.
 * Over a day header (never selected) it is the row on the anchor's side of
 * the header: the range has not reached the next group yet.
 */
export function rangeEndAt<R>(items: readonly Item<R>[], y: number, anchorIndex: number): R | null {
  let first = -1;
  let last = -1;
  for (let i = 0; i < items.length; i++) {
    if (items[i]!.kind === "row") {
      if (first < 0) first = i;
      last = i;
    }
  }
  if (first < 0) return null;
  const rowOf = (i: number) => (items[i] as Extract<Item<R>, { kind: "row" }>).row;
  const top = items[first]!.top;
  const end = items[last]!;
  if (y < top) return rowOf(first);
  if (y >= end.top + end.height) return rowOf(last);
  // The item that holds y.
  let lo = 0;
  let hi = items.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (items[mid]!.top <= y) lo = mid;
    else hi = mid - 1;
  }
  const it = items[lo]!;
  if (it.kind === "row") return it.row;
  // A header: the nearest row before it when the anchor is above, else the nearest after it.
  const down = anchorIndex < rowIndexAfter(items, lo);
  if (down) {
    for (let i = lo - 1; i >= 0; i--) if (items[i]!.kind === "row") return rowOf(i);
  }
  for (let i = lo + 1; i < items.length; i++) if (items[i]!.kind === "row") return rowOf(i);
  for (let i = lo - 1; i >= 0; i--) if (items[i]!.kind === "row") return rowOf(i);
  return null;
}

/** The index (in the rows) of the first row after the item at `at`, or the number of rows. */
function rowIndexAfter<R>(items: readonly Item<R>[], at: number): number {
  for (let i = at + 1; i < items.length; i++) {
    const it = items[i]!;
    if (it.kind === "row") return it.index;
  }
  return Number.MAX_SAFE_INTEGER;
}

/**
 * Pixels per frame to scroll the list while a range is dragged, negative
 * upwards, for the pointer at `y` (window coordinates) and the list between
 * `top` and `bottom`. Zero outside the bands; inside, from {@link SCROLL_MIN}
 * at the band's inner edge to {@link SCROLL_MAX} at {@link SCROLL_BAND}
 * pixels beyond the list's edge and further.
 */
export function autoScrollSpeed(y: number, top: number, bottom: number, band = SCROLL_BAND): number {
  const speed = (depth: number) => SCROLL_MIN + ((SCROLL_MAX - SCROLL_MIN) * Math.min(depth, 2 * band)) / (2 * band);
  if (y <= top + band) return -speed(top + band - y);
  if (y >= bottom - band) return speed(y - (bottom - band));
  return 0;
}

/**
 * How a dragged range combines with the selection from before the press:
 * replace it; add to it (Cmd, or Ctrl outside macOS, on an unselected row);
 * take the range out of it (the same key on a selected row, as the Finder
 * does); or run from the old anchor (Shift), like a Shift-click.
 */
export type DragMode = "replace" | "add" | "remove" | "extend";

export interface DragKeys {
  /** Cmd on macOS, Ctrl elsewhere. */
  toggle: boolean;
  shift: boolean;
}

/** One press-and-drag selection, from the press to the release. */
export interface DragSession {
  order: readonly number[];
  /** The selection before the press, given back by Escape. */
  before: Selection;
  /** The rows the selection is made of before the press: the selection, or the open row. */
  base: readonly number[];
  /** Where the range starts: the pressed row, or the old anchor with Shift. */
  anchor: number;
  mode: DragMode;
}

/** Starts a drag selection on the row `pressed`; `current` is the open row. */
export function beginDragSelect(
  order: readonly number[],
  before: Selection,
  current: number | null,
  pressed: number,
  keys: DragKeys,
): DragSession {
  const base = before.ids.length > 0 ? before.ids : current !== null ? [current] : [];
  let mode: DragMode = "replace";
  let anchor = pressed;
  if (keys.shift) {
    mode = "extend";
    const old = before.anchor ?? current;
    if (old !== null && order.includes(old)) anchor = old;
  } else if (keys.toggle) {
    mode = base.includes(pressed) ? "remove" : "add";
  }
  return { order, before, base, anchor, mode };
}

/** The rows from `a` to `b` in list order, both included; empty when either is not listed. */
function range(order: readonly number[], a: number, b: number): number[] {
  const i = order.indexOf(a);
  const j = order.indexOf(b);
  if (i < 0 || j < 0) return [];
  return order.slice(Math.min(i, j), Math.max(i, j) + 1);
}

/** The rows selected while the range runs from the session's anchor to `end`, in list order. */
export function dragTo(s: DragSession, end: number): number[] {
  const r = range(s.order, s.anchor, end);
  if (s.mode === "replace" || s.mode === "extend") return r;
  const inRange = new Set(r);
  const base = new Set(s.base);
  if (s.mode === "add") return s.order.filter((id) => base.has(id) || inRange.has(id));
  return s.order.filter((id) => base.has(id) && !inRange.has(id));
}

/**
 * What the release on `end` leaves: the new selection, and the row to open
 * when one row is left (as a click on it would), else null. Two rows or more
 * show the selection pane with the row under the release (ux-50).
 */
export function finishDragSelect(s: DragSession, end: number): { selection: Selection; open: number | null } {
  const ids = dragTo(s, end);
  if (ids.length === 1) return { selection: { ids: [], anchor: ids[0]! }, open: ids[0]! };
  if (ids.length === 0) return { selection: { ids: [], anchor: null }, open: null };
  const last = ids.includes(end) ? end : (s.before.last ?? null);
  return { selection: { ids, anchor: s.anchor, last }, open: null };
}

/** Escape during the drag: the selection from before the press, unchanged. */
export function cancelDragSelect(s: DragSession): Selection {
  return s.before;
}
