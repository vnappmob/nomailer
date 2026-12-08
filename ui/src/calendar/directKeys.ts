/**
 * The keyboard side of direct manipulation on the calendar (card ux-114,
 * slice 3, "Keys" in the Design Reference): which key moves or resizes the
 * focused event, how a run of key presses adds up to one pending change, how
 * the slot cursor of the time grid moves, and how the arrow keys walk from one
 * event to the next. Pure functions; the views read the keys and draw.
 *
 * Deviation from the approved table, forced by `lib/shortcuts.ts`: Option+Left
 * and Option+Right (Alt elsewhere) already change the period, so a move by one
 * day is Cmd+Option+Left and Right (Ctrl+Alt elsewhere), the family of the
 * view keys Cmd+Option+1 to 4.
 */
import { DAY_MINUTES, DAY_SECONDS, MIN_LENGTH, SNAP } from "./direct.ts";

/** What the focused event is: in the time grid, in its all-day row, or in Month. */
export type KeyMode = "timed" | "allday" | "month";

/** The part of a keyboard event the mapping reads. */
export interface KeyLike {
  key: string;
  altKey: boolean;
  shiftKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}

/**
 * One key press: a move by `minutes` and `days` (in Month, `days` also carries
 * the week step of Option+Up and Down), or a change of the end by `amount`
 * (minutes in the time grid, days in the all-day row).
 */
export type KeyStep = { kind: "move"; minutes: number; days: number } | { kind: "length"; amount: number };

const DIRECTION: Record<string, { sign: number; vertical: boolean }> = {
  ArrowUp: { sign: -1, vertical: true },
  ArrowDown: { sign: 1, vertical: true },
  ArrowLeft: { sign: -1, vertical: false },
  ArrowRight: { sign: 1, vertical: false },
};

/** Days in a week: the step of Option+Up and Down in Month. */
export const WEEK_DAYS = 7;

/**
 * The step a key press stands for on a focused event, or null.
 *
 * - Option+Up / Down: 15 minutes earlier or later; in Month, a week.
 * - Cmd+Option+Left / Right (Ctrl+Alt elsewhere): a day earlier or later.
 * - Shift+Option+Up / Down: the end 15 minutes earlier or later (time grid).
 * - Shift+Option+Left / Right: the last day one day earlier or later (all-day row).
 */
export function eventKeyStep(e: KeyLike, mac: boolean, mode: KeyMode): KeyStep | null {
  const d = DIRECTION[e.key];
  if (!d || !e.altKey) return null;
  const mod = mac ? e.metaKey : e.ctrlKey;
  const stray = mac ? e.ctrlKey : e.metaKey;
  if (stray) return null;
  if (mod) return !e.shiftKey && !d.vertical ? { kind: "move", minutes: 0, days: d.sign } : null;
  if (!e.shiftKey) {
    if (!d.vertical) return null;
    if (mode === "timed") return { kind: "move", minutes: d.sign * SNAP, days: 0 };
    if (mode === "month") return { kind: "move", minutes: 0, days: d.sign * WEEK_DAYS };
    return null;
  }
  if (mode === "timed" && d.vertical) return { kind: "length", amount: d.sign * SNAP };
  if (mode === "allday" && !d.vertical) return { kind: "length", amount: d.sign };
  return null;
}

/** The change a run of key presses has added up to, not yet saved. */
export interface KeyEdit {
  /** Days later (negative: earlier). */
  days: number;
  /** Minutes later, time grid only. */
  minutes: number;
  /** The end later (negative: earlier): minutes in the time grid, days in the all-day row. */
  length: number;
}

export const NO_EDIT: KeyEdit = { days: 0, minutes: 0, length: 0 };

/** The event the keys act on, in the unit of its view. */
export interface KeyBounds {
  /** Start and end: minutes into the shown day in the time grid; days (0 and the span) elsewhere. */
  start: number;
  end: number;
  /** The shortest it may be, in the same unit. */
  min: number;
  /** The end of the shown day (1440) in the time grid, which a vertical move and the length stay inside; Infinity elsewhere. */
  max: number;
}

/** Bounds of an event of the time grid, `start` and `end` in minutes into the shown day. */
export const timedBounds = (start: number, end: number): KeyBounds => ({ start, end, min: MIN_LENGTH, max: DAY_MINUTES });

/** Bounds of a bar of `span` whole days. */
export const dayBounds = (span: number): KeyBounds => ({ start: 0, end: span, min: 1, max: Infinity });

const clamp = (n: number, lo: number, hi: number) => Math.min(Math.max(n, lo), Math.max(lo, hi));

/** `edit` after one more key press. Moving up or down stops at the ends of the day; the length never drops below the shortest. */
export function applyStep(edit: KeyEdit, step: KeyStep, b: KeyBounds): KeyEdit {
  if (step.kind === "move") {
    const days = edit.days + step.days;
    const minutes = Number.isFinite(b.max) ? clamp(edit.minutes + step.minutes, -b.start, b.max - (b.end + edit.length)) : edit.minutes + step.minutes;
    return { ...edit, days, minutes };
  }
  const lo = b.min - (b.end - b.start);
  const hi = Number.isFinite(b.max) ? b.max - (b.end + edit.minutes) : Infinity;
  return { ...edit, length: clamp(edit.length + step.amount, lo, hi) };
}

/** Nothing to save. */
export function isNoEdit(edit: KeyEdit): boolean {
  return edit.days === 0 && edit.minutes === 0 && edit.length === 0;
}

/** How far the start and the end moved, in seconds, as the move and resize callbacks take them. */
export function editSeconds(edit: KeyEdit, mode: KeyMode): { startBy: number; endBy: number } {
  const startBy = edit.days * DAY_SECONDS + edit.minutes * 60;
  return { startBy, endBy: startBy + edit.length * (mode === "timed" ? 60 : DAY_SECONDS) };
}

// ---- the slot cursor of the time grid ------------------------------------------------

/** The step of the slot cursor, minutes. */
export const SLOT = 30;

/** A range of free time chosen with the keys: a column and minutes into the day. */
export interface Slot {
  day: number;
  start: number;
  end: number;
}

/** The first cursor: a half hour at `at` minutes (rounded down to the step) in column `day`. */
export function firstSlot(day: number, at: number): Slot {
  const start = clamp(Math.floor(at / SLOT) * SLOT, 0, DAY_MINUTES - SLOT);
  return { day, start, end: start + SLOT };
}

/**
 * The cursor after an arrow key (no other modifier than Shift), or null for any other key.
 * Up and down move it half an hour; left and right a day; Shift+Up and Shift+Down
 * shorten or extend the range by 15 minutes, to at least 15 minutes.
 */
export function moveSlot(slot: Slot, e: KeyLike, columns: number): Slot | null {
  const d = DIRECTION[e.key];
  if (!d || e.altKey || e.ctrlKey || e.metaKey) return null;
  if (e.shiftKey) {
    if (!d.vertical) return null;
    return { ...slot, end: clamp(slot.end + d.sign * SNAP, slot.start + MIN_LENGTH, DAY_MINUTES) };
  }
  if (!d.vertical) return { ...slot, day: clamp(slot.day + d.sign, 0, Math.max(0, columns - 1)) };
  const length = slot.end - slot.start;
  const start = clamp(slot.start + d.sign * SLOT, 0, DAY_MINUTES - length);
  return { ...slot, start, end: start + length };
}

// ---- from one event to the next -----------------------------------------------------

/** An event as a stop of the arrow keys: its key, column and start minute. */
export interface Stop {
  key: string;
  day: number;
  start: number;
}

/**
 * The event an arrow key goes to from `from`, or null to stay. Up and down walk
 * the same day by start time; left and right go to the nearest day with an event
 * in that direction and pick the one whose start is closest in time.
 */
export function nextStop(stops: Stop[], from: string, key: string): string | null {
  const d = DIRECTION[key];
  const here = stops.find((s) => s.key === from);
  if (!d || !here) return null;
  if (d.vertical) {
    const col = stops.filter((s) => s.day === here.day).sort((a, b) => a.start - b.start || a.key.localeCompare(b.key));
    return col[col.findIndex((s) => s.key === from) + d.sign]?.key ?? null;
  }
  const days = [...new Set(stops.map((s) => s.day))].filter((x) => (d.sign > 0 ? x > here.day : x < here.day)).sort((a, b) => d.sign * (a - b));
  const day = days[0];
  if (day === undefined) return null;
  const col = stops.filter((s) => s.day === day);
  return col.reduce((best, s) => (Math.abs(s.start - here.start) < Math.abs(best.start - here.start) ? s : best)).key;
}

/** The next or previous key in reading order (Month and the all-day row): Left and Up go back, Right and Down forward. */
export function nextInOrder(keys: string[], from: string, key: string): string | null {
  const d = DIRECTION[key];
  const at = keys.indexOf(from);
  return d && at >= 0 ? (keys[at + d.sign] ?? null) : null;
}

/** An arrow key with no modifier: the focus moves between events. */
export function isPlainArrow(e: KeyLike): boolean {
  return Object.hasOwn(DIRECTION, e.key) && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey;
}

/** The quiet time after the last key press before the change is saved, in milliseconds. */
export const COMMIT_AFTER_MS = 1000;
