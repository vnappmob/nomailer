/**
 * The arithmetic of direct manipulation on the calendar (card ux-114, "Rules
 * for every drag on the calendar" in the Design Reference): 15-minute steps in
 * the time grid, whole days in Month and the all-day row, the shortest event,
 * the create and resize ranges, and the words of the live label and the Undo
 * notices. Pure functions; the views read the pointer and draw, these decide.
 */
import { addDays } from "./dates.ts";

/** Minutes per step: the move's step, and the create and resize steps. */
export const SNAP = 15;
/** The shortest event a drag makes or leaves. */
export const MIN_LENGTH = SNAP;
/** Minutes in a day. */
export const DAY_MINUTES = 1440;
/** Pixels the pointer must move before a press is a drag; below it, it is a click. */
export const DRAG_THRESHOLD = 4;

/** `minutes` rounded to the nearest step. */
export function snap(minutes: number): number {
  return Math.round(minutes / SNAP) * SNAP;
}

/**
 * The range a drag on empty time makes: from where it was pressed to where
 * the pointer is, in steps. Dragging upward swaps the ends, so the pressed
 * time becomes the end. At least {@link MIN_LENGTH} long, inside one day.
 */
export function createRange(anchor: number, current: number): { start: number; end: number } {
  const a = clamp(snap(anchor), 0, DAY_MINUTES);
  const c = clamp(snap(current), 0, DAY_MINUTES);
  let start = Math.min(a, c);
  let end = Math.max(a, c);
  if (end - start < MIN_LENGTH) end = start + MIN_LENGTH;
  if (end > DAY_MINUTES) {
    end = DAY_MINUTES;
    start = DAY_MINUTES - MIN_LENGTH;
  }
  return { start, end };
}

/**
 * The range after dragging one edge to `pointer` (minutes into the day of the
 * edge). The other edge stays; the event keeps at least {@link MIN_LENGTH} and
 * never crosses midnight.
 */
export function resizeRange(edge: "top" | "bottom", start: number, end: number, pointer: number): { start: number; end: number } {
  const at = snap(pointer);
  if (edge === "bottom") return { start, end: clamp(at, start + MIN_LENGTH, Math.max(DAY_MINUTES, end)) };
  return { start: clamp(at, Math.min(0, start), end - MIN_LENGTH), end };
}

/** Whole steps of `pixels` at `hourHeight` pixels an hour, as minutes. */
export function pixelsToMinutes(pixels: number, hourHeight: number): number {
  return snap((pixels / hourHeight) * 60);
}

/** The column under `x` (pixels from the left of the columns), kept inside the grid. */
export function columnAt(x: number, width: number, columns: number): number {
  if (columns <= 0 || width <= 0) return 0;
  return clamp(Math.floor((x / width) * columns), 0, columns - 1);
}

/** A press that has moved far enough to be a drag. */
export function passedThreshold(dx: number, dy: number): boolean {
  return Math.abs(dx) > DRAG_THRESHOLD || Math.abs(dy) > DRAG_THRESHOLD;
}

/** "1 h 30 min", "45 min", "2 h". */
export function lengthText(minutes: number): string {
  const total = Math.round(Math.abs(minutes));
  const h = Math.floor(total / 60);
  const m = total % 60;
  if (h > 0 && m > 0) return `${h} h ${m} min`;
  return h > 0 ? `${h} h` : `${m} min`;
}

/** "1 day later, 30 min earlier"; empty when nothing moved. */
export function shiftText(days: number, minutes: number): string {
  const parts: string[] = [];
  if (days !== 0) parts.push(`${Math.abs(days) === 1 ? "1 day" : `${Math.abs(days)} days`} ${days > 0 ? "later" : "earlier"}`);
  if (minutes !== 0) parts.push(`${lengthText(minutes)} ${minutes > 0 ? "later" : "earlier"}`);
  return parts.join(", ");
}

function clamp(n: number, lo: number, hi: number): number {
  return Math.min(Math.max(n, lo), hi);
}

// ---- whole days: Month and the all-day row (slice 2) ---------------------------

/** Seconds in a civil day, the unit of a move by days. */
export const DAY_SECONDS = 86_400;

/**
 * The cell of a grid of equal cells under a point, as an index into the cells
 * in reading order, kept inside the grid: a point above, below or beside it
 * counts as the nearest cell. `grid` is the box of the cells (the header row
 * and a week-number column excluded) and `cellHeight` the height of one row.
 */
export function cellAt(
  x: number,
  y: number,
  grid: { left: number; top: number; width: number; cellHeight: number },
  columns: number,
  rows: number,
): number {
  if (columns <= 0 || rows <= 0 || grid.width <= 0 || grid.cellHeight <= 0) return 0;
  const col = columnAt(x - grid.left, grid.width, columns);
  const row = clamp(Math.floor((y - grid.top) / grid.cellHeight), 0, rows - 1);
  return row * columns + col;
}

/** The days from `a` to `b` as calendar days, whole across a change to or from summer time. */
export function daysBetween(a: Date, b: Date): number {
  return Math.round((Date.UTC(b.getFullYear(), b.getMonth(), b.getDate()) - Date.UTC(a.getFullYear(), a.getMonth(), a.getDate())) / 86_400_000);
}

/**
 * `ms` moved by `seconds` on the viewer's wall clock: whole days keep the time
 * of day across a change to or from summer time, the rest is added as it is.
 */
export function shiftMs(ms: number, seconds: number): number {
  const days = Math.trunc(seconds / DAY_SECONDS);
  return addDays(new Date(ms), days).getTime() + (seconds - days * DAY_SECONDS) * 1000;
}

/** The days from the pressed one to the one under the pointer, first to last, in either direction. */
export function spanRange(anchor: number, current: number): { first: number; last: number } {
  return { first: Math.min(anchor, current), last: Math.max(anchor, current) };
}

/**
 * The days after dragging one end of a bar of days to `pointer` (a day index):
 * the other end stays and the bar keeps at least one day. `lo` and `hi` are the
 * first and last day the view shows.
 */
export function extendRange(edge: "left" | "right", first: number, last: number, pointer: number, lo: number, hi: number): { first: number; last: number } {
  if (edge === "right") return { first, last: clamp(pointer, first, Math.max(hi, last)) };
  return { first: clamp(pointer, Math.min(lo, first), last), last };
}

/** "1 day", "3 days". */
export function daysText(n: number): string {
  return Math.abs(n) === 1 ? "1 day" : `${Math.abs(n)} days`;
}

const dayFormat = (d: Date, month: boolean): string =>
  d.toLocaleDateString(undefined, month ? { weekday: "short", day: "numeric", month: "short" } : { weekday: "short", day: "numeric" });

/** "Thu 26 Nov", or "Mon 9 – Wed 11 Nov" over several days (the month on both ends when it differs). */
export function spanLabel(first: Date, last: Date): string {
  if (daysBetween(first, last) <= 0) return dayFormat(first, true);
  return `${dayFormat(first, first.getMonth() !== last.getMonth())} – ${dayFormat(last, true)}`;
}
