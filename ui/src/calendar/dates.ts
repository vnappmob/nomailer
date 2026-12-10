/**
 * Date arithmetic and layout for the calendar views, without the DOM. Days
 * are on the viewer's clock (the system zone, which the core is told by
 * name); weeks start on the day chosen in Settings, Calendar (card p4-22),
 * Monday unless changed. Tested in `ui/tests/calendar.test.mjs`.
 */

export type View = "day" | "workweek" | "week" | "month";

export const DAY_MS = 86_400_000;

/** Midnight at the start of the day of `t`, local time. */
export function startOfDay(t: number | Date): Date {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d;
}

/** `d` plus `n` calendar days, keeping the wall-clock time across DST changes. */
export function addDays(d: Date, n: number): Date {
  const out = new Date(d);
  out.setDate(out.getDate() + n);
  return out;
}

export function addMonths(d: Date, n: number): Date {
  const out = new Date(d.getFullYear(), d.getMonth() + n, 1);
  out.setDate(Math.min(d.getDate(), daysInMonth(out)));
  return out;
}

export function daysInMonth(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
}

/** The first day of the week, as `Date.getDay()` (0 Sunday, 1 Monday, 6 Saturday). */
export type WeekStart = 0 | 1 | 6;

let defaultWeekStart: WeekStart = 1;

/**
 * Sets the first day of the week that the functions here use when they are
 * not given one: the calendar preference, set by each window when it loads
 * the preferences, so date pickers outside the calendar follow it too.
 */
export function setWeekStart(day: WeekStart) {
  defaultWeekStart = day;
}

export function currentWeekStart(): WeekStart {
  return defaultWeekStart;
}

/** The first day of the week of `d`. */
export function startOfWeek(d: Date, weekStart: WeekStart = defaultWeekStart): Date {
  const day = startOfDay(d);
  return addDays(day, -((day.getDay() - weekStart + 7) % 7));
}

/** The seven weekdays (as `Date.getDay()`) in the order a week starting on `weekStart` shows them. */
export function weekdayOrder(weekStart: WeekStart = defaultWeekStart): number[] {
  return Array.from({ length: 7 }, (_, i) => (weekStart + i) % 7);
}

/** The ISO week number of a row of days: the week that holds its Thursday. */
export function rowWeek(row: Date[]): { week: number; year: number } {
  const thursday = row.find((d) => d.getDay() === 4) ?? row[0] ?? new Date();
  return isoWeek(thursday);
}

/**
 * The ISO 8601 week number of `d` (weeks start on Monday; week 1 holds the
 * year's first Thursday) and the year that week belongs to.
 */
export function isoWeek(d: Date): { week: number; year: number } {
  // Work on the UTC calendar date so that a DST change cannot move the day.
  const day = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  day.setUTCDate(day.getUTCDate() + 4 - (day.getUTCDay() || 7));
  const year = day.getUTCFullYear();
  const week = Math.ceil(((day.getTime() - Date.UTC(year, 0, 1)) / DAY_MS + 1) / 7);
  return { week, year };
}

export function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** The days a view shows around `anchor`. Month: whole weeks covering the month. */
export function viewDays(view: View, anchor: Date, weekStart: WeekStart = defaultWeekStart): Date[] {
  if (view === "day") return [startOfDay(anchor)];
  const first = startOfWeek(anchor, weekStart);
  if (view === "week") return Array.from({ length: 7 }, (_, i) => addDays(first, i));
  if (view === "workweek") {
    // Monday to Friday of that week, wherever the week starts.
    const monday = addDays(first, (1 - weekStart + 7) % 7);
    return Array.from({ length: 5 }, (_, i) => addDays(monday, i));
  }
  const firstOfMonth = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
  const start = startOfWeek(firstOfMonth, weekStart);
  const last = new Date(anchor.getFullYear(), anchor.getMonth(), daysInMonth(anchor));
  const end = addDays(startOfWeek(last, weekStart), 7);
  const days: Date[] = [];
  for (let d = start; d < end; d = addDays(d, 1)) days.push(d);
  return days;
}

/**
 * `next` unless it holds the same days as `prev`, then `prev`: the views
 * clear what is in progress (a block waiting for its title, a selection)
 * when the array of days changes, so a recomputation that lands on the same
 * period (Settings read again when the window regains focus) must keep it.
 */
export function keepDays(prev: Date[] | null, next: Date[]): Date[] {
  if (prev && prev.length === next.length && prev.every((d, i) => d.getTime() === next[i]?.getTime())) return prev;
  return next;
}

/**
 * Where a view opens for "today" (on opening the calendar, Today, and a view
 * change while on today; ux-02 F23): today, except that Work week and Week
 * on a Saturday or Sunday open on the coming week, whose working days are
 * next. Day and Month always hold today.
 */
export function todayAnchor(view: View, now: Date): Date {
  const day = startOfDay(now);
  const weekday = day.getDay();
  if ((view === "workweek" || view === "week") && (weekday === 6 || weekday === 0)) {
    return addDays(day, weekday === 6 ? 2 : 1);
  }
  return day;
}

/** The anchor after moving one view length forward (`+1`) or back (`-1`). */
export function step(view: View, anchor: Date, dir: 1 | -1): Date {
  if (view === "day") return addDays(anchor, dir);
  if (view === "month") return addMonths(anchor, dir);
  return addDays(anchor, 7 * dir);
}

/** The weeks of the mini month for `month`, each seven days from the first day of the week. */
export function monthWeeks(month: Date, weekStart: WeekStart = defaultWeekStart): Date[][] {
  const days = viewDays("month", month, weekStart);
  const weeks: Date[][] = [];
  for (let i = 0; i < days.length; i += 7) weeks.push(days.slice(i, i + 7));
  // Always six rows, so the pane does not jump between months.
  let last = days[days.length - 1] ?? startOfWeek(month, weekStart);
  while (weeks.length < 6) {
    const from = last;
    last = addDays(from, 7);
    weeks.push(Array.from({ length: 7 }, (_, i) => addDays(from, i + 1)));
  }
  return weeks;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** `YYYY-MM-DDTHH:MM:SS` of a local date-time. */
export function localText(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** `YYYY-MM-DD` of a local date. */
export function dateText(d: Date): string {
  return localText(d).slice(0, 10);
}

/** Splits `YYYY-MM-DDTHH:MM:SS` into the date and `HH:MM` for inputs. */
export function splitLocal(s: string): { date: string; time: string } {
  return { date: s.slice(0, 10), time: s.slice(11, 16) || "00:00" };
}

/** Joins a date input and a time input into `YYYY-MM-DDTHH:MM:SS`. */
export function joinLocal(date: string, time: string): string {
  return `${date}T${time || "00:00"}:00`;
}

/** Seconds between two local date-times on the same clock (civil arithmetic). */
export function civilDiff(a: string, b: string): number {
  return (civilMs(b) - civilMs(a)) / 1000;
}

function civilMs(s: string): number {
  const [date = "", time = "00:00:00"] = s.split("T");
  const [y = 1970, m = 1, d = 1] = date.split("-").map(Number);
  const [hh = 0, mm = 0, ss = 0] = time.split(":").map(Number);
  return Date.UTC(y, m - 1, d, hh, mm, ss);
}

/** `s` moved by `seconds` on its own clock. */
export function civilAdd(s: string, seconds: number): string {
  const t = new Date(civilMs(s) + seconds * 1000);
  return `${t.getUTCFullYear()}-${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())}T${pad(t.getUTCHours())}:${pad(t.getUTCMinutes())}:${pad(t.getUTCSeconds())}`;
}

/** JSCalendar day code of a local date. */
export function dayCode(d: Date): string {
  return ["su", "mo", "tu", "we", "th", "fr", "sa"][d.getDay()] ?? "mo";
}

/** Minutes since local midnight of the day `day` (may be negative or above 1440). */
export function minutesInto(t: number, day: Date): number {
  return (t - day.getTime()) / 60_000;
}

export interface Placed<T> {
  item: T;
  /** Column within its cluster of overlapping events, and the cluster's width in columns. */
  column: number;
  columns: number;
  top: number;
  bottom: number;
}

/**
 * Lays out timed events of one day: events that overlap share the width
 * (design system, "Calendar event"). `top` and `bottom` are minutes since
 * midnight clamped to the day; an event shorter than `minMinutes` is drawn
 * that tall.
 */
export function layoutDay<T extends { start: number; end: number }>(
  items: T[],
  day: Date,
  minMinutes = 20,
): Placed<T>[] {
  const sorted = [...items].sort((a, b) => a.start - b.start || b.end - a.end);
  const placed: Placed<T>[] = [];
  let cluster: Placed<T>[] = [];
  let clusterEnd = -Infinity;
  let columnEnds: number[] = [];
  const flush = () => {
    for (const p of cluster) p.columns = columnEnds.length;
    cluster = [];
    columnEnds = [];
  };
  for (const item of sorted) {
    const top = Math.max(0, minutesInto(item.start, day));
    const bottom = Math.min(1440, Math.max(top + minMinutes, minutesInto(item.end, day)));
    if (top >= clusterEnd) flush();
    let column = columnEnds.findIndex((end) => end <= top);
    if (column === -1) {
      column = columnEnds.length;
      columnEnds.push(bottom);
    } else {
      columnEnds[column] = bottom;
    }
    const p = { item, column, columns: 1, top, bottom };
    cluster.push(p);
    placed.push(p);
    clusterEnd = Math.max(clusterEnd, bottom);
  }
  flush();
  return placed;
}

/** Whether an occurrence touches the local day `day`. */
export function onDay(o: { start: number; end: number }, day: Date): boolean {
  const from = day.getTime();
  const until = addDays(day, 1).getTime();
  return o.start < until && (o.end > from || (o.end === o.start && o.start >= from));
}

/** A day is shown in the all-day row when it is all day or spans at least a day. */
export function isAllDayLike(o: { start: number; end: number; allDay: boolean }): boolean {
  return o.allDay || o.end - o.start >= DAY_MS;
}

/** The working hours used for shading, in minutes since midnight. */
export interface WorkHours {
  start: number;
  end: number;
  /** Working days, 0 = Sunday. */
  days: number[];
}

/** Reminder choices in the editor, in minutes before the start. */
export const REMINDERS: { minutes: number | null; label: string }[] = [
  { minutes: null, label: "None" },
  { minutes: 0, label: "At start time" },
  { minutes: 5, label: "5 minutes before" },
  { minutes: 15, label: "15 minutes before" },
  { minutes: 30, label: "30 minutes before" },
  { minutes: 60, label: "1 hour before" },
  { minutes: 1440, label: "1 day before" },
];

export type RepeatChoice = "none" | "daily" | "weekdays" | "weekly" | "monthly" | "yearly" | "custom";

/** The editor's choice for a repeat pattern. */
export function repeatChoice(
  r: { frequency: string; interval: number; byDay: string[] } | null,
  custom: boolean,
): RepeatChoice {
  if (!r) return "none";
  if (custom || r.interval !== 1) return "custom";
  if (r.frequency === "weekly" && [...r.byDay].sort().join() === "fr,mo,th,tu,we") return "weekdays";
  if (r.frequency === "weekly" && r.byDay.length <= 1) return "weekly";
  if (r.frequency === "weekly") return "custom";
  if (r.byDay.length) return "custom";
  return r.frequency as RepeatChoice;
}

/** The repeat pattern for a choice; `null` for none, `undefined` to keep a custom one. */
export function repeatFor(
  choice: RepeatChoice,
  start: Date,
  until: string | null,
  count: number | null,
): { frequency: string; interval: number; byDay: string[]; until: string | null; count: number | null } | null | undefined {
  const end = { until: until || null, count: until ? null : count };
  switch (choice) {
    case "none":
      return null;
    case "custom":
      return undefined;
    case "weekdays":
      return { frequency: "weekly", interval: 1, byDay: ["mo", "tu", "we", "th", "fr"], ...end };
    case "weekly":
      return { frequency: "weekly", interval: 1, byDay: [dayCode(start)], ...end };
    default:
      return { frequency: choice, interval: 1, byDay: [], ...end };
  }
}

/** Index of the calendar colour (`--cal-1` … `--cal-4`) for a calendar's position. */
export function colourIndex(position: number): number {
  return (((position % 4) + 4) % 4) + 1;
}
