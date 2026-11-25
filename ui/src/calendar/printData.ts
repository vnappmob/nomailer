// The data a calendar print is built from (card p4-20): the days of the view
// and what is on each, from the occurrences the view already holds. Pure; the
// document itself is built by `lib/printDoc.ts`.

import type { CalendarPrint, PrintDay, PrintItem } from "../lib/printDoc.ts";
import { isAllDayLike, onDay, type View } from "./dates.ts";

/** What an occurrence needs to be printed. */
export interface PrintOccurrence {
  start: number;
  end: number;
  allDay: boolean;
  title: string;
  location: string | null;
  /** The colour of its calendar, when it has a plain one. */
  colour: string | null;
}

const hhmm = (t: number) => new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

function item(o: PrintOccurrence, day: Date): PrintItem {
  let time: string;
  if (isAllDayLike(o)) time = "All day";
  else {
    // A timed event that continues past midnight shows only the part on this day.
    const from = day.getTime();
    time = `${hhmm(Math.max(o.start, from))} – ${hhmm(o.end)}`;
  }
  return { time, title: o.title.trim() || "(no title)", location: o.location?.trim() || null, colour: o.colour };
}

/** The items of one day: all-day items first, then by start. */
export function dayItems(occurrences: PrintOccurrence[], day: Date): PrintItem[] {
  return occurrences
    .filter((o) => onDay(o, day))
    .sort((a, b) => Number(isAllDayLike(b)) - Number(isAllDayLike(a)) || a.start - b.start)
    .map((o) => item(o, day));
}

/** The weekday headings of a view, Monday first. */
export function weekdayHeadings(days: Date[], columns: number): string[] {
  return days.slice(0, columns).map((d) => d.toLocaleDateString(undefined, { weekday: "short" }));
}

/** The calendar of a view as the data of its print. `heading` is the view's title. */
export function calendarPrintData(view: View, anchor: Date, days: Date[], occurrences: PrintOccurrence[], heading: string): CalendarPrint {
  const kind: CalendarPrint["kind"] = view === "day" ? "day" : view === "month" ? "month" : "week";
  const columns = view === "workweek" ? 5 : 7;
  const label = (d: Date) =>
    kind === "month"
      ? String(d.getDate())
      : d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  const printDays: PrintDay[] = days.map((d) => ({
    label: label(d),
    inRange: view !== "month" || (d.getMonth() === anchor.getMonth() && d.getFullYear() === anchor.getFullYear()),
    items: dayItems(occurrences, d),
  }));
  return { title: heading, kind, weekdays: kind === "day" ? [] : weekdayHeadings(days, columns), days: printDays };
}
