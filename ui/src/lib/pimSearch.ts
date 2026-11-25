import type { ContactHit, EventHit, PimSearchResults } from "../bridge";

/** Pause after typing before the calendar and contacts are searched. */
export const PIM_SEARCH_DELAY_MS = 120;

export const noPimResults: PimSearchResults = { events: [], eventTotal: 0, contacts: [], contactTotal: 0 };

/** Whether anything was found. */
export function anyHits(r: PimSearchResults): boolean {
  return r.eventTotal > 0 || r.contactTotal > 0;
}

/** "and 3 more", or null when every match is shown. */
export function moreNote(shown: number, total: number, noun: string): string | null {
  const rest = total - shown;
  if (rest <= 0) return null;
  return `and ${rest} more ${noun}${rest === 1 ? "" : "s"}`;
}

/**
 * When an event hit takes place, for the second line of its row: the date,
 * with the time unless the event lasts all day. An event with no occurrence
 * near now has no date to show.
 */
export function hitWhen(hit: EventHit, locale?: string): string {
  if (hit.outsideWindow) return "Repeats outside the nearby years";
  const start = new Date(hit.start);
  const date = new Intl.DateTimeFormat(locale, { weekday: "short", day: "numeric", month: "short", year: "numeric" }).format(
    start,
  );
  if (hit.allDay) return `${date}, all day`;
  const time = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit" }).format(start);
  return `${date}, ${time}`;
}

/** The second line of an event row: when, and where if the event has a place. */
export function eventDetail(hit: EventHit, locale?: string): string {
  const when = hitWhen(hit, locale);
  return hit.location ? `${when} · ${hit.location}` : when;
}

/** The second line of a contact row. */
export function contactDetail(hit: ContactHit): string {
  return hit.subtitle;
}
