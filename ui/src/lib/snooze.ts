/**
 * Snooze (card ux-56, D61): the menu's choices as times in the user's own
 * zone, and the "Snoozed until" text of a row. The core keeps the time as a
 * keyword and moves the message; see "Snooze and pin" in
 * docs/02-architecture.md. Tested in `ui/tests/snooze.test.mjs`.
 */

/** One choice of the Snooze menu; `at` in seconds since the Unix epoch, null for "Choose a date…". */
export interface SnoozeChoice {
  label: string;
  at: number | null;
}

const at = (d: Date) => Math.floor(d.getTime() / 1000);

function day(now: Date, plusDays: number, hour: number): Date {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + plusDays, hour, 0, 0, 0);
}

/**
 * The quick choices for `now`, in order, then "Choose a date…":
 * - Later today: three hours ahead, on the hour; left out from 18:00.
 * - Tomorrow: 08:00 tomorrow.
 * - This weekend: Saturday 09:00; left out on Saturday and Sunday.
 * - Next week: Monday 08:00 of next week.
 */
export function snoozeChoices(now: Date): SnoozeChoice[] {
  const out: SnoozeChoice[] = [];
  if (now.getHours() < 18) {
    const later = new Date(now.getTime());
    later.setHours(later.getHours() + 3 + (later.getMinutes() > 0 || later.getSeconds() > 0 ? 1 : 0), 0, 0, 0);
    out.push({ label: "Later today", at: at(later) });
  }
  out.push({ label: "Tomorrow", at: at(day(now, 1, 8)) });
  const weekday = now.getDay(); // 0 Sunday … 6 Saturday
  if (weekday !== 0 && weekday !== 6) out.push({ label: "This weekend", at: at(day(now, 6 - weekday, 9)) });
  const toMonday = weekday === 0 ? 1 : 8 - weekday;
  out.push({ label: "Next week", at: at(day(now, toMonday, 8)) });
  out.push({ label: "Choose a date…", at: null });
  return out;
}

/** The time a menu choice shows beside its label: "Tue 08:00", or "15:00" today. */
export function choiceHint(seconds: number, now: Date, locale?: string): string {
  const d = new Date(seconds * 1000);
  const time = d.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  const sameDay = d.toDateString() === now.toDateString();
  return sameDay ? time : `${d.toLocaleDateString(locale, { weekday: "short" })} ${time}`;
}

/**
 * The time of the "Choose a date…" field (local `YYYY-MM-DDTHH:MM`), or an
 * error when it is not a valid time after `now`.
 */
export function customSnooze(value: string, now: Date): { at: number } | { error: string } {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/.exec(value);
  if (!m) return { error: "Enter a date and a time." };
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]));
  if (d.getMonth() !== Number(m[2]) - 1 || d.getDate() !== Number(m[3])) return { error: "Enter a date and a time." };
  if (d.getTime() <= now.getTime()) return { error: "Choose a time in the future." };
  return { at: at(d) };
}

/** "Until Tue 08:00" for a row of the Snoozed folder; "Due now" once the time has passed. */
export function snoozedText(seconds: number, now: Date, locale?: string): string {
  if (seconds * 1000 <= now.getTime()) return "Due now";
  const d = new Date(seconds * 1000);
  const time = d.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === now.toDateString()) return `Until ${time}`;
  const days = (d.getTime() - now.getTime()) / 86_400_000;
  if (days < 6) return `Until ${d.toLocaleDateString(locale, { weekday: "short" })} ${time}`;
  return `Until ${d.toLocaleDateString(locale, { day: "numeric", month: "short" })}`;
}
