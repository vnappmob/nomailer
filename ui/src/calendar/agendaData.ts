/**
 * Reads what the calendar peek and the My Day pane show (card ux-118): every
 * calendar account's calendars and occurrences for a range, from the local
 * store only (invariant 1), keeping the calendars the Calendar module shows.
 * Colours follow the Calendar module's: the calendar's own, else its
 * subscription's account colour, else a preset by its place in the list.
 */

import type { Account, CalendarInfo, CoreBridge, Occurrence } from "../bridge";
import { accountColour } from "../lib/accounts";
import { withPairs } from "../lib/dav";
import { paneOrder } from "../lib/sharing";
import { calendarOnly } from "../lib/subscriptions";
import { colourStyle } from "./colours";
import { colourIndex } from "./dates";
import { HIDDEN_KEY, SHOWN_KEY, calendarShown, readByAccount } from "./visibility";

export interface AgendaData {
  /** Occurrences in shown calendars. */
  occurrences: Occurrence[];
  /** Any calendar at all, shown or not (the "No calendars yet" state). */
  anyCalendar: boolean;
  styleOf: (o: Occurrence) => string;
  calendarName: (o: Occurrence) => string;
}

export const ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

/** The accounts read, in the Calendar module's order. */
export function calendarAccounts(accounts: readonly Account[]): Account[] {
  return withPairs(paneOrder(accounts.filter((a) => a.calendar !== false)));
}

export async function readAgenda(bridge: CoreBridge, accounts: readonly Account[], from: Date, until: Date): Promise<AgendaData> {
  const cal = bridge.calendar;
  const offering = calendarAccounts(accounts);
  const read = await Promise.all(
    offering.map(async (account) => {
      const [cals, list] = await Promise.all([
        cal.listCalendars(account.id),
        cal.listOccurrences(account.id, Math.floor(from.getTime() / 1000), Math.floor(until.getTime() / 1000), ZONE),
      ]);
      return { account, cals, list };
    }),
  );
  const store = () => localStorage;
  const hidden = readByAccount(store, HIDDEN_KEY);
  const shown = readByAccount(store, SHOWN_KEY);
  const calendars: { c: CalendarInfo; account: Account }[] = read.flatMap((r) => r.cals.map((c) => ({ c, account: r.account })));
  const position = new Map(calendars.map((x, i) => [x.c.id, i] as const));
  const byId = new Map(calendars.map((x) => [x.c.id, x] as const));
  const visible = new Set(calendars.filter((x) => calendarShown(hidden, shown, x.account.id, x.c)).map((x) => x.c.id));
  const seen = new Set<string>();
  const occurrences = read
    .flatMap((r) => r.list)
    .filter((o) => o.calendarIds.some((id) => visible.has(id)))
    .filter((o) => {
      // An event in two calendars of one account is listed once.
      const key = `${o.eventId}/${o.recurrenceId ?? ""}`;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  const styleOf = (o: Occurrence) => {
    const x = byId.get(o.calendarIds[0] ?? -1);
    const token = x && calendarOnly(x.account) ? accountColour(accounts, x.account.id) : null;
    return colourStyle(x?.c.color, token ?? colourIndex(x ? (position.get(x.c.id) ?? 0) : 0));
  };
  const calendarName = (o: Occurrence) => byId.get(o.calendarIds[0] ?? -1)?.c.name ?? "Calendar";
  return { occurrences, anyCalendar: calendars.length > 0, styleOf, calendarName };
}
