/**
 * Calendar preferences: the work week and work hours (which shade the time
 * grids outside them) and week numbers. Per installation, in `localStorage`
 * (shared by the main window and the Settings window), like the appearance
 * preferences in `lib/prefs.ts`. A failed read gives the default; a failed
 * write keeps the choice until the app closes. Tested in
 * `ui/tests/calendar.test.mjs`.
 *
 * The Settings "Calendar" page writes these keys; see "Calendar settings"
 * in docs/06-design-system.md.
 */

import type { WeekStart, WorkHours } from "./dates";

export interface CalendarPrefs {
  workHours: WorkHours;
  /** Week numbers (ISO 8601) in the month view and the small calendar. */
  weekNumbers: boolean;
  /** The first day of the week (card p4-22): 0 Sunday, 1 Monday, 6 Saturday. */
  weekStart: WeekStart;
}

/** The choices Settings offers for the first day of the week. */
export const WEEK_STARTS: readonly { day: WeekStart; label: string }[] = [
  { day: 1, label: "Monday" },
  { day: 0, label: "Sunday" },
  { day: 6, label: "Saturday" },
];

export const KEYS = {
  workStart: "calendarWorkStart",
  workEnd: "calendarWorkEnd",
  workDays: "calendarWorkDays",
  weekNumbers: "calendarWeekNumbers",
  weekStart: "calendarWeekStart",
} as const;

/** 08:00 to 17:00, Monday to Friday (days as `Date.getDay()`, 0 = Sunday). */
export const DEFAULT_WORK_HOURS: WorkHours = { start: 8 * 60, end: 17 * 60, days: [1, 2, 3, 4, 5] };

export const DEFAULTS: Readonly<CalendarPrefs> = { workHours: DEFAULT_WORK_HOURS, weekNumbers: false, weekStart: 1 };

function weekStart(value: string | null): WeekStart {
  return value === "0" ? 0 : value === "6" ? 6 : 1;
}

type StorageLike = Pick<Storage, "getItem" | "setItem">;

function read(storage: () => StorageLike, key: string): string | null {
  try {
    return storage().getItem(key);
  } catch {
    return null;
  }
}

/** Minutes since midnight from a stored value, or null if it is not one. */
function minutes(value: string | null): number | null {
  if (value === null || !/^\d{1,4}$/.test(value)) return null;
  const n = Number(value);
  return n >= 0 && n <= 24 * 60 ? n : null;
}

function days(value: string | null): number[] | null {
  if (value === null) return null;
  const list = value
    .split(",")
    .filter((s) => s !== "")
    .map(Number);
  if (!list.every((n) => Number.isInteger(n) && n >= 0 && n <= 6)) return null;
  return [...new Set(list)].sort((a, b) => a - b);
}

export function loadCalendarPrefs(storage: () => StorageLike): CalendarPrefs {
  let start = minutes(read(storage, KEYS.workStart)) ?? DEFAULT_WORK_HOURS.start;
  let end = minutes(read(storage, KEYS.workEnd)) ?? DEFAULT_WORK_HOURS.end;
  // An empty or backwards range would shade the whole day; use the default.
  if (end <= start) {
    start = DEFAULT_WORK_HOURS.start;
    end = DEFAULT_WORK_HOURS.end;
  }
  return {
    workHours: { start, end, days: days(read(storage, KEYS.workDays)) ?? DEFAULT_WORK_HOURS.days },
    weekNumbers: read(storage, KEYS.weekNumbers) === "true",
    weekStart: weekStart(read(storage, KEYS.weekStart)),
  };
}

export function saveCalendarPrefs(storage: () => StorageLike, prefs: CalendarPrefs) {
  try {
    const s = storage();
    s.setItem(KEYS.workStart, String(prefs.workHours.start));
    s.setItem(KEYS.workEnd, String(prefs.workHours.end));
    s.setItem(KEYS.workDays, prefs.workHours.days.join(","));
    s.setItem(KEYS.weekNumbers, String(prefs.weekNumbers));
    s.setItem(KEYS.weekStart, String(prefs.weekStart));
  } catch {
    // The choice then lasts until the app closes.
  }
}

/** Whether a `storage` event key is one of these preferences. */
export function isCalendarPrefKey(key: string | null): boolean {
  return key === null || (Object.values(KEYS) as string[]).includes(key);
}

/** `HH:MM` for minutes since midnight, the value the time field takes. */
export function minutesToTime(minutes: number): string {
  const m = Math.max(0, Math.min(24 * 60 - 1, Math.round(minutes)));
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}

/** Minutes since midnight from `HH:MM`, or null if it is not a time. */
export function timeToMinutes(time: string): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(time);
  if (!m) return null;
  const hours = Number(m[1]);
  const mins = Number(m[2]);
  return hours < 24 && mins < 60 ? hours * 60 + mins : null;
}

/** The first problem with work hours the Settings page would save, in words; null when there is none. */
export function workHoursProblem(hours: WorkHours): string | null {
  if (hours.end <= hours.start) return "The end of the work day must be after its start.";
  return null;
}

/** The days with `day` (0 = Sunday) added or removed, in order. */
export function toggleWorkDay(days: readonly number[], day: number): number[] {
  const next = days.includes(day) ? days.filter((d) => d !== day) : [...days, day];
  return next.sort((a, b) => a - b);
}
