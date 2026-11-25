/**
 * The logic of the web client's in-page reminders, without the DOM: which
 * alerts are new since the last check, what a browser notification says,
 * the tab title, and whether notifications can be offered. Tested in
 * `ui/tests/inpageReminders.test.mjs`. See "P4: reminders in the web
 * client" in docs/02-architecture.md.
 */

import type { Reminder } from "../bridge";

/** localStorage key of the opt-in to browser notifications (a per-browser convenience). */
export const OPT_IN_KEY = "reminderNotifications";

/** How often the page asks the core which alerts are due, in milliseconds. */
export const CHECK_MS = 10_000;

/** At most this many notifications are shown for one check; the panel lists all. */
export const MAX_NOTIFICATIONS = 3;

/** Names one alert at one fire time; a moved event or a snooze gives a new key. */
export const alertKey = (r: Reminder): string =>
  `${r.accountId}/${r.emailId ?? ""}/${r.eventId}/${r.recurrenceId ?? ""}/${r.alert}/${r.fireAt}`;

/**
 * The alerts of `list` that were not announced before. `announced` is
 * updated: it keeps the keys of `list` only, so an alert that was dismissed
 * or snoozed and later comes back is announced again.
 */
export function takeFresh(list: readonly Reminder[], announced: Set<string>): Reminder[] {
  const now = new Set(list.map(alertKey));
  const fresh = list.filter((r) => !announced.has(alertKey(r)));
  announced.clear();
  for (const k of now) announced.add(k);
  return fresh;
}

const MINUTE = 60_000;

/** The text of a browser notification: the title, and when the event starts. */
export function notificationOf(r: Reminder, now: number): { title: string; body: string; tag: string } {
  const left = r.start - now;
  let when: string;
  if (r.kind === "followUp") return { title: r.title || "(no subject)", body: "Follow up", tag: alertKey(r) };
  if (r.allDay) when = "All day";
  else if (left >= MINUTE) when = `Starts in ${Math.floor(left / MINUTE)} min`;
  else if (left > -MINUTE) when = "Starting now";
  else when = `Started ${Math.floor(-left / MINUTE)} min ago`;
  return {
    title: r.title || "(No title)",
    body: [when, r.location ?? r.calendar].filter(Boolean).join(" · "),
    tag: alertKey(r),
  };
}

/** The tab title with the number of alerts that are due, when there are any. */
export function tabTitle(base: string, count: number): string {
  return count > 0 ? `(${count}) ${base}` : base;
}

export type NotifyState =
  /** The browser has no notifications, or the page may not use them. */
  | "unsupported"
  /** The user blocked them in the browser; only the browser's settings change that. */
  | "blocked"
  /** Not turned on. */
  | "off"
  /** Turned on and allowed. */
  | "on";

/**
 * Whether browser notifications are on. The user's opt-in and the browser's
 * permission must both hold; permission alone never turns them on.
 */
export function notifyState(permission: NotificationPermission | null, optIn: boolean): NotifyState {
  if (permission === null) return "unsupported";
  if (permission === "denied") return "blocked";
  return optIn && permission === "granted" ? "on" : "off";
}

/** The stored opt-in; a failed read means off. */
export function readOptIn(storage: Pick<Storage, "getItem"> | undefined): boolean {
  try {
    return storage?.getItem(OPT_IN_KEY) === "1";
  } catch {
    return false;
  }
}

/** Stores the opt-in; a failed write keeps the choice until the tab closes (the caller holds it). */
export function writeOptIn(storage: Pick<Storage, "setItem" | "removeItem"> | undefined, on: boolean): void {
  try {
    if (on) storage?.setItem(OPT_IN_KEY, "1");
    else storage?.removeItem(OPT_IN_KEY);
  } catch {
    // A convenience only.
  }
}
