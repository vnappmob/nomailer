/**
 * Pure rules of the calendar inside Mail (card ux-118): the My Day pane and
 * its peeks from the rail's Calendar button and the My Day button (card
 * ux-128). Where the pane goes in the window, when a peek opens and closes,
 * and which events the pane shows. See "Calendar in Mail: peek
 * and My Day" in docs/02-architecture.md; tests in `ui/tests/myDay.test.mjs`.
 */

import { addDays, startOfDay } from "./dates.ts";

// ---- where the My Day pane goes ------------------------------------------------

/** The pane's width. */
export const MYDAY_WIDTH = 264;
/** The message list gives way down to this width to make room for a docked pane. */
export const MYDAY_LIST_MIN = 320;
/** A docked pane never leaves the reading pane narrower than this. */
export const MYDAY_READER_MIN = 560;

export type MyDayPlace = "dock" | "overlay";

export interface MyDayInputs {
  /** Width of the mail shell (the window less the rail), in CSS pixels; 0 while unmeasured. */
  shell: number;
  /** Width of the folder pane as shown; ignored when it is a flyout. */
  folders: number;
  /** Width of the message list as shown (beside a reading pane on the right). */
  list: number;
  /** The folder pane is a flyout (below the 1100 px breakpoint). */
  flyout: boolean;
  /** One pane at a time (below the 860 px breakpoint, or no reading pane). */
  single: boolean;
  /** Where the reading pane sits when both show. */
  reader: "right" | "bottom" | "off";
}

/**
 * Docked beside the reading pane when it keeps MYDAY_READER_MIN after the
 * list gives way down to MYDAY_LIST_MIN (reading pane on the right), or when
 * the list and reading column keeps it (reading pane below). Otherwise, and
 * always below the breakpoints, the pane opens over the content.
 */
export function myDayPlace(s: MyDayInputs): MyDayPlace {
  if (s.shell <= 0 || s.flyout || s.single || s.reader === "off") return "overlay";
  const room = s.shell - s.folders - MYDAY_WIDTH;
  if (s.reader === "bottom") return room >= MYDAY_READER_MIN ? "dock" : "overlay";
  return room - MYDAY_LIST_MIN >= MYDAY_READER_MIN ? "dock" : "overlay";
}

/** The message list's width while the pane is docked: it gives way first, never below MYDAY_LIST_MIN. */
export function dockedListWidth(s: MyDayInputs): number {
  const room = s.shell - s.folders - MYDAY_WIDTH - MYDAY_READER_MIN;
  return Math.max(MYDAY_LIST_MIN, Math.min(s.list, room));
}

/** The overlay's width: the pane's, or the window less 48 px in a very narrow window. */
export function overlayWidth(shell: number): number {
  return shell > 0 ? Math.max(200, Math.min(MYDAY_WIDTH, shell - 48)) : MYDAY_WIDTH;
}

// ---- stored state ------------------------------------------------------------------

/** localStorage keys: the pane is on; its mini month is collapsed. UI conveniences only. */
export const MYDAY_KEY = "myDay";
export const MYDAY_MONTH_KEY = "myDayMonth";

type Store = Pick<Storage, "getItem" | "setItem">;

/** Reads a flag; a failed read gives the default. */
export function readFlag(storage: () => Store, key: string, fallback: boolean): boolean {
  try {
    const v = storage().getItem(key);
    return v === null ? fallback : v === "1";
  } catch {
    return fallback;
  }
}

/** Writes a flag; a failed write keeps the choice until the app closes. */
export function writeFlag(storage: () => Store, key: string, on: boolean): void {
  try {
    storage().setItem(key, on ? "1" : "0");
  } catch {
    // Lasts until the app closes.
  }
}

// ---- the peeks ---------------------------------------------------------------------

/** Where a peek comes from: the My Day button (on the right) or the rail's Calendar button (on the left). */
export type PeekFrom = "button" | "rail";

export interface PeekInputs {
  from: PeekFrom;
  /** The module in view. */
  module: string;
  /** Some account offers calendars. */
  calendar: boolean;
  /** The My Day pane is shown, docked or over the content. */
  shown: boolean;
  /** The narrow window's folder flyout is open. */
  flyoutOpen: boolean;
}

/**
 * Whether a peek may open (card ux-128, screen mdp-spec). The My Day
 * button's: in Mail, while the pane is not shown (then the button shows its
 * tooltip only) and the folder flyout is closed. The rail's: in every module
 * but Calendar.
 */
export function peekAllowed(s: PeekInputs): boolean {
  if (!s.calendar) return false;
  if (s.from === "rail") return s.module !== "calendar";
  return s.module === "mail" && !s.shown && !s.flyoutOpen;
}

/** The pointer rests this long on the button before the peek opens. */
export const PEEK_OPEN_MS = 500;
/** The peek closes this long after the pointer left both the button and the peek. */
export const PEEK_CLOSE_MS = 300;

export interface Timers {
  set: (run: () => void, ms: number) => unknown;
  clear: (handle: unknown) => void;
}

/**
 * Hover intent for a peek: `enter` and `leave` come from the button and
 * the peek alike; the peek opens after resting PEEK_OPEN_MS and closes
 * PEEK_CLOSE_MS after the pointer left both. Passing through quickly opens
 * nothing; coming back before the close keeps it open.
 */
export class HoverIntent {
  private handle: unknown = null;
  private open = false;
  private readonly onopen: () => void;
  private readonly onclose: () => void;
  private readonly timers: Timers;
  constructor(
    onopen: () => void,
    onclose: () => void,
    timers: Timers = {
      set: (run, ms) => setTimeout(run, ms),
      clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
    },
  ) {
    this.onopen = onopen;
    this.onclose = onclose;
    this.timers = timers;
  }

  private cancel() {
    if (this.handle !== null) this.timers.clear(this.handle);
    this.handle = null;
  }

  /** The pointer is over the button or the peek. */
  enter() {
    this.cancel();
    if (this.open) return;
    this.handle = this.timers.set(() => {
      this.handle = null;
      this.open = true;
      this.onopen();
    }, PEEK_OPEN_MS);
  }

  /** The pointer left the button or the peek. */
  leave() {
    this.cancel();
    if (!this.open) return;
    this.handle = this.timers.set(() => {
      this.handle = null;
      this.open = false;
      this.onclose();
    }, PEEK_CLOSE_MS);
  }

  /** Opened another way (a key, a right-click): no timer, the state follows. */
  opened() {
    this.cancel();
    this.open = true;
  }

  /** Closed another way (Escape, a click outside, a choice). */
  closed() {
    this.cancel();
    this.open = false;
  }

  dispose() {
    this.cancel();
  }
}

// ---- agenda ------------------------------------------------------------------------

/** What the agenda needs of an occurrence. */
export interface AgendaEvent {
  start: number;
  end: number;
  allDay: boolean;
  title: string;
  location: string | null;
  status: string | null;
  myStatus: string | null;
  showAs?: string;
}

export interface AgendaRow<T extends AgendaEvent = AgendaEvent> {
  o: T;
  /** "09:00", or "All day". */
  time: string;
  allDay: boolean;
  /** Ended before now. */
  past: boolean;
  /** In progress now. */
  now: boolean;
  tentative: boolean;
}

export interface AgendaDay<T extends AgendaEvent = AgendaEvent> {
  day: Date;
  rows: AgendaRow<T>[];
  /** The now line goes before this timed row (rows.length: after the last); -1 when the day is not today. */
  nowAt: number;
  /** Today has events, but none after now. */
  nothingElse: boolean;
}

const DAY = 86_400_000;

/** Two-digit 24-hour time, as the design draws it. */
export function clock(t: number): string {
  const d = new Date(t);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function touches(o: AgendaEvent, day: Date): boolean {
  const from = day.getTime();
  const until = addDays(day, 1).getTime();
  return o.start < until && (o.end > from || (o.end === o.start && o.start >= from));
}

function isTentative(o: AgendaEvent): boolean {
  return o.status === "tentative" || o.myStatus === "tentative" || o.showAs === "tentative";
}

/** Events shown in the agenda: the user's declined meetings and cancelled events are left out. */
function shown(o: AgendaEvent): boolean {
  return o.myStatus !== "declined" && o.status !== "cancelled";
}

/** A day's rows: all-day events first (by title), then timed events by start. */
export function dayRows<T extends AgendaEvent>(list: readonly T[], day: Date, now: number): AgendaDay<T> {
  const today = startOfDay(now).getTime() === day.getTime();
  const on = list.filter((o) => shown(o) && touches(o, day));
  const allDayLike = (o: T) => o.allDay || o.end - o.start >= DAY;
  const allDay = on.filter(allDayLike).sort((a, b) => a.start - b.start || a.title.localeCompare(b.title));
  const timed = on.filter((o) => !allDayLike(o)).sort((a, b) => a.start - b.start || a.end - b.end);
  const row = (o: T, isAll: boolean): AgendaRow<T> => ({
    o,
    time: isAll ? "All day" : o.start < day.getTime() ? "00:00" : clock(o.start),
    allDay: isAll,
    past: o.end <= now,
    now: !isAll && o.start <= now && now < o.end,
    tentative: isTentative(o),
  });
  const rows = [...allDay.map((o) => row(o, true)), ...timed.map((o) => row(o, false))];
  let nowAt = -1;
  if (today) {
    const first = rows.findIndex((r) => !r.allDay && r.o.start > now);
    nowAt = first < 0 ? rows.length : first;
  }
  const nothingElse = today && rows.length > 0 && rows.every((r) => r.past);
  return { day, rows, nowAt, nothingElse };
}

/** "Today", "Tomorrow", or the weekday, relative to `now`. */
export function dayName(day: Date, now: number): string {
  const today = startOfDay(now);
  if (day.getTime() === today.getTime()) return "Today";
  if (day.getTime() === addDays(today, 1).getTime()) return "Tomorrow";
  return day.toLocaleDateString("en-GB", { weekday: "long" });
}

/** "Wed 25 Nov". */
export function shortDate(day: Date): string {
  return day.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" });
}

/** The pane's foot line for the day after the one shown: "Tomorrow: 3 events, first at 09:00". */
export function nextDayLine<T extends AgendaEvent>(next: AgendaDay<T>, now: number): string {
  const name = dayName(next.day, now);
  const label = name === "Today" || name === "Tomorrow" ? name : `${name} ${next.day.getDate()}`;
  if (next.rows.length === 0) return `${label}: no events`;
  const first = next.rows.find((r) => !r.allDay);
  const n = next.rows.length === 1 ? "1 event" : `${next.rows.length} events`;
  return first ? `${label}: ${n}, first at ${first.time}` : `${label}: ${n}`;
}

/** What a screen reader says for a row: "10:00 to 11:00, Vendor review prep, Room 3, now". */
export function rowLabel(r: AgendaRow): string {
  const when = r.allDay ? "All day" : `${clock(r.o.start)} to ${clock(r.o.end)}`;
  const parts = [when, r.o.title || "(No title)"];
  if (r.o.location) parts.push(r.o.location);
  if (r.now) parts.push("now");
  else if (r.past) parts.push("ended");
  if (r.tentative) parts.push("tentative");
  return parts.join(", ");
}

/** The first `https:` address in an event's location, for Join; null without one. */
export function meetingLink(location: string | null): string | null {
  const m = /https:\/\/[^\s<>"')]+/i.exec(location ?? "");
  return m ? m[0] : null;
}

/** The index of the row the keyboard starts on: the event in progress, else the next; -1 for none. */
export function focusRow(rows: readonly AgendaRow[], now: number): number {
  const live = rows.findIndex((r) => !r.allDay && r.o.start <= now && now < r.o.end);
  if (live >= 0) return live;
  return rows.findIndex((r) => !r.allDay && r.o.start > now);
}
