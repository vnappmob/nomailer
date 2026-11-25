/**
 * Layout of the virtualized message list: rows of one fixed height and,
 * when the rows are in date order, day-group headers of another fixed
 * height ("Today", "Yesterday", …). Both heights are fixed, so the
 * position of every item is known without measuring, and the visible window
 * is found by binary search. See "P1: virtualized message list" in
 * docs/02-architecture.md.
 */

export const HEADER_HEIGHT = 28;

export type DateGroup =
  | "Today"
  | "Yesterday"
  | "Earlier this week"
  | "Last week"
  | "Earlier this month"
  | "Last month"
  | "Older"
  | "No date";

/** Start of each dated group at `now`, in milliseconds, newest group first. */
type Bounds = readonly (readonly [DateGroup, number])[];

/** The start of each day group seen at `now`. Weeks start on Monday; days are local. */
function groupBounds(now: Date): Bounds {
  const y = now.getFullYear();
  const m = now.getMonth();
  const d = now.getDate();
  const weekday = (now.getDay() + 6) % 7;
  return [
    ["Today", new Date(y, m, d).getTime()],
    ["Yesterday", new Date(y, m, d - 1).getTime()],
    ["Earlier this week", new Date(y, m, d - weekday).getTime()],
    ["Last week", new Date(y, m, d - weekday - 7).getTime()],
    ["Earlier this month", new Date(y, m, 1).getTime()],
    ["Last month", new Date(y, m - 1, 1).getTime()],
  ];
}

function groupIn(seconds: number | null, bounds: Bounds): DateGroup {
  if (seconds === null) return "No date";
  const t = seconds * 1000;
  for (const [group, start] of bounds) if (t >= start) return group;
  return "Older";
}

/** The group of a message received at `seconds` (Unix time), seen at `now`. Weeks start on Monday; days are local. */
export function dateGroup(seconds: number | null, now: Date): DateGroup {
  return groupIn(seconds, groupBounds(now));
}

export type Item<R> =
  | { kind: "header"; label: DateGroup; top: number; height: number }
  | { kind: "row"; row: R; index: number; top: number; height: number };

export interface Layout<R> {
  items: Item<R>[];
  /** Top of each row by its index in the rows. */
  rowTop: number[];
  height: number;
}

/** True when every row is not newer than the one before it; rows without a date only at the end. */
export function inDateOrder(dates: (number | null)[]): boolean {
  for (let i = 1; i < dates.length; i++) {
    const a = dates[i - 1] ?? null;
    const b = dates[i] ?? null;
    if (a === null) {
      if (b !== null) return false;
    } else if (b !== null && b > a) {
      return false;
    }
  }
  return true;
}

/**
 * Places the rows, with a header before each new day group when `groups` is
 * true and the rows are in date order. O(n) in the number of rows.
 */
export function layout<R>(
  rows: readonly R[],
  dateOf: (row: R) => number | null,
  rowHeight: number,
  groups: boolean,
  now: Date,
): Layout<R> {
  const dates = rows.map(dateOf);
  const withHeaders = groups && inDateOrder(dates);
  // Computed once: building dates for every row made a 50,000-row layout
  // several times slower (card p1-exit-01).
  const bounds = groupBounds(now);
  const items: Item<R>[] = [];
  const rowTop: number[] = [];
  let top = 0;
  let current: DateGroup | null = null;
  rows.forEach((row, index) => {
    if (withHeaders) {
      const g = groupIn(dates[index] ?? null, bounds);
      if (g !== current) {
        items.push({ kind: "header", label: g, top, height: HEADER_HEIGHT });
        top += HEADER_HEIGHT;
        current = g;
      }
    }
    rowTop.push(top);
    items.push({ kind: "row", row, index, top, height: rowHeight });
    top += rowHeight;
  });
  return { items, rowTop, height: top };
}

/** Index of the first item that ends below `y`. */
function firstEndingBelow<R>(items: readonly Item<R>[], y: number): number {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const it = items[mid];
    if (it && it.top + it.height <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The items to render for a viewport, with `overscan` extra items on each side: [first, last). */
export function visibleRange<R>(
  items: readonly Item<R>[],
  scrollTop: number,
  viewport: number,
  overscan: number,
): [number, number] {
  const first = Math.max(0, firstEndingBelow(items, scrollTop) - overscan);
  const last = Math.min(items.length, firstEndingBelow(items, scrollTop + viewport) + 1 + overscan);
  return [first, last];
}
