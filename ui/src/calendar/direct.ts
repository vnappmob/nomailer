/**
 * The arithmetic of direct manipulation in the time grid (card ux-114, "Rules
 * for every drag on the calendar" in the Design Reference): 15-minute steps,
 * the shortest event, the create and resize ranges, and the words of the live
 * label and the Undo notices. Pure functions; the grid reads the pointer and
 * draws, these decide.
 */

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
