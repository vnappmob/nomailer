/**
 * Which calendar a new event starts in (card ux-89), and the two choices that
 * decide it, kept per installation in `localStorage` beside the other
 * calendar preferences (shared by the main window and the Settings window).
 * Nothing here is written to a server. Tested in `ui/tests/new-event.test.mjs`.
 *
 * Order, first that gives a calendar wins:
 * 1. an event made on the grid while exactly one calendar is shown, and it can be changed: that calendar;
 * 2. Settings, "New events go to": the calendar used last (default) or a fixed one;
 * 3. the fallback the app always had: the first writable calendar the server marks as default, else the first writable one.
 */

export const NEW_EVENT_KEYS = {
  target: "calendarNewTarget",
  last: "calendarLastUsed",
} as const;

/** "The calendar I used last", or one calendar kept with its name, which outlives the calendar. */
export type NewEventTarget = { kind: "last" } | { kind: "fixed"; id: number; name: string };

export interface NewEventPrefs {
  target: NewEventTarget;
  /** The calendar of the new event the user saved or sent last. */
  lastUsed: number | null;
}

export const DEFAULT_NEW_EVENT_PREFS: Readonly<NewEventPrefs> = { target: { kind: "last" }, lastUsed: null };

type StorageLike = Pick<Storage, "getItem" | "setItem">;

function read(storage: () => StorageLike, key: string): string | null {
  try {
    return storage().getItem(key);
  } catch {
    return null;
  }
}

function id(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : null;
}

export function loadNewEventPrefs(storage: () => StorageLike): NewEventPrefs {
  let target: NewEventTarget = { kind: "last" };
  const raw = read(storage, NEW_EVENT_KEYS.target);
  if (raw !== null && raw !== "last") {
    try {
      const v = JSON.parse(raw) as { id?: unknown; name?: unknown };
      const n = id(v?.id);
      if (n !== null && typeof v.name === "string") target = { kind: "fixed", id: n, name: v.name };
    } catch {
      // An unreadable value is the default.
    }
  }
  const last = read(storage, NEW_EVENT_KEYS.last);
  return { target, lastUsed: last !== null && /^\d+$/.test(last) ? Number(last) : null };
}

export function saveNewEventTarget(storage: () => StorageLike, target: NewEventTarget) {
  try {
    storage().setItem(NEW_EVENT_KEYS.target, target.kind === "last" ? "last" : JSON.stringify({ id: target.id, name: target.name }));
  } catch {
    // The choice then lasts until the app closes.
  }
}

export function saveLastUsedCalendar(storage: () => StorageLike, calendarId: number) {
  try {
    storage().setItem(NEW_EVENT_KEYS.last, String(calendarId));
  } catch {
    // Forgotten when the app closes.
  }
}

/** Whether a `storage` event key is one of these choices. */
export function isNewEventKey(key: string | null): boolean {
  return key === null || (Object.values(NEW_EVENT_KEYS) as string[]).includes(key);
}

export interface PickableCalendar {
  id: number;
  name: string;
  isDefault: boolean;
  mayWrite: boolean;
}

export type PickReason = "grid" | "choice" | "last" | "fallback";

export interface NewEventPick {
  id: number | null;
  reason: PickReason;
  /** The name of the calendar Settings points to when it is gone, for the notice; else null. */
  missing: string | null;
}

/**
 * The calendar the fallback gives: the first writable one the server marks as
 * default, else the first writable one. `calendars` starts with the default
 * account's, as the editor's list does.
 */
export function fallbackCalendar<T extends PickableCalendar>(calendars: readonly T[]): T | null {
  return calendars.find((c) => c.isDefault && c.mayWrite) ?? calendars.find((c) => c.mayWrite) ?? null;
}

/**
 * The calendars a new event may go to in the order the fallback reads them:
 * the default account's first (when it has one that can be changed), then the
 * other accounts' in their order.
 */
export function newEventOrder<C extends PickableCalendar>(
  groups: readonly { accountId: number; calendars: readonly C[] }[],
  defaultAccountId: number | null,
): C[] {
  const canWrite = (g: { calendars: readonly C[] }) => g.calendars.some((c) => c.mayWrite);
  const home = groups.find((g) => g.accountId === defaultAccountId && canWrite(g)) ?? groups.find(canWrite);
  const first = home?.calendars ?? [];
  return [...first, ...groups.flatMap((g) => g.calendars).filter((c) => !first.includes(c))];
}

export function pickCalendar<T extends PickableCalendar>(input: {
  calendars: readonly T[];
  /** Ids of the calendars shown on the grid now. */
  shown: ReadonlySet<number>;
  /** The event is made by a double click or a drag on the grid. */
  fromGrid: boolean;
  prefs: NewEventPrefs;
}): NewEventPick {
  const { calendars, shown, fromGrid, prefs } = input;
  const writable = (n: number | null) => calendars.find((c) => c.id === n && c.mayWrite) ?? null;
  if (fromGrid && shown.size === 1) {
    const only = writable([...shown][0] ?? null);
    if (only) return { id: only.id, reason: "grid", missing: null };
  }
  let missing: string | null = null;
  if (prefs.target.kind === "fixed") {
    const chosen = writable(prefs.target.id);
    if (chosen) return { id: chosen.id, reason: "choice", missing: null };
    missing = prefs.target.name;
  } else {
    const last = writable(prefs.lastUsed);
    if (last) return { id: last.id, reason: "last", missing: null };
  }
  return { id: fallbackCalendar(calendars)?.id ?? null, reason: "fallback", missing };
}

/**
 * What the editor's list says under a calendar to explain the choice:
 * "Your choice in Settings" or "Used last", and "Default on the server" for
 * the one the server marks; nothing for the rest.
 */
export function calendarNote(c: PickableCalendar, prefs: NewEventPrefs): string | null {
  const parts: string[] = [];
  if (prefs.target.kind === "fixed") {
    if (prefs.target.id === c.id && c.mayWrite) parts.push("Your choice in Settings");
  } else if (prefs.lastUsed === c.id && c.mayWrite) parts.push("Used last");
  if (c.isDefault && c.mayWrite) parts.push("Default on the server");
  if (!c.mayWrite) parts.push("Read-only");
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** The notice under the Settings choice when the chosen calendar is gone. */
export function unavailableText(missing: string, now: string | null): string {
  return now === null
    ? `${missing} is no longer available, and no calendar can take new events.`
    : `${missing} is no longer available. New events go to ${now} for now.`;
}

/** The label of a calendar in a sentence: "Calendar (Work)" with several accounts, else the name. */
export function calendarLabel(name: string, account: string | null): string {
  return account ? `${name} (${account})` : name;
}
