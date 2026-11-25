/**
 * Follow-up flags (card p4-23): the due text of a message row, the user's
 * day as the core needs it, and the follow-up menu's choices. The core
 * computes the keywords; see "Follow-up flags" in docs/02-architecture.md.
 * Tested in `ui/tests/followup.test.mjs`.
 */
import type { DateContext, FollowUpTarget } from "../bridge";

const pad = (n: number) => String(n).padStart(2, "0");

/** `YYYY-MM-DD` of a local date. */
export function isoDay(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** The local date of `YYYY-MM-DD`, at midnight; null when it is not one. */
export function parseDay(day: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return isoDay(d) === day ? d : null;
}

/** What the core needs to place a quick choice: today, the zone offset (east positive) and the reminder setting. */
export function dateContext(now: Date, reminders: boolean): DateContext {
  return { today: isoDay(now), offsetMinutes: -now.getTimezoneOffset(), reminders };
}

const DAY_MS = 86_400_000;

/**
 * The due text beside a flag: "Due today", "Due tomorrow", "Due Fri" within
 * a week, else "Due 3 Dec"; `overdue` when the date has passed.
 */
export function dueText(due: string, now: Date, locale?: string): { text: string; overdue: boolean } {
  const d = parseDay(due);
  if (!d) return { text: "", overdue: false };
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const days = Math.round((d.getTime() - today.getTime()) / DAY_MS);
  const overdue = days < 0;
  if (days === 0) return { text: "Due today", overdue };
  if (days === 1) return { text: "Due tomorrow", overdue };
  if (days > 1 && days < 7) return { text: `Due ${d.toLocaleDateString(locale, { weekday: "short" })}`, overdue };
  const sameYear = d.getFullYear() === now.getFullYear();
  const text = d.toLocaleDateString(locale, sameYear ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" });
  return { text: `Due ${text}`, overdue };
}

/** The follow-up menu, in order; `null` marks the separator. */
export const FOLLOW_UP_CHOICES: readonly ({ label: string; target: FollowUpTarget | "custom" } | null)[] = [
  { label: "Today", target: { kind: "today" } },
  { label: "Tomorrow", target: { kind: "tomorrow" } },
  { label: "This week", target: { kind: "thisWeek" } },
  { label: "Next week", target: { kind: "nextWeek" } },
  { label: "No date", target: { kind: "noDate" } },
  { label: "Custom…", target: "custom" },
  null,
  { label: "Mark complete", target: { kind: "complete" } },
  { label: "Clear flag", target: { kind: "clear" } },
];

/**
 * The target of the Custom… dialog: a date (`YYYY-MM-DD` or empty) and an
 * optional reminder as local `YYYY-MM-DDTHH:MM`; null with a reason when a
 * field is not valid.
 */
export function customTarget(due: string, remind: string | null): { target: FollowUpTarget } | { error: string } {
  if (due !== "" && !parseDay(due)) return { error: "Enter the date as YYYY-MM-DD." };
  let remindAt: number | null = null;
  if (remind !== null && remind !== "") {
    const m = /^(\d{4}-\d{2}-\d{2})T(\d{2}):(\d{2})$/.exec(remind);
    const day = m ? parseDay(m[1]!) : null;
    if (!m || !day) return { error: "Enter the reminder as a date and a time." };
    day.setHours(Number(m[2]), Number(m[3]));
    remindAt = Math.floor(day.getTime() / 1000);
  }
  return { target: { kind: "custom", due: due === "" ? null : due, remindAt } };
}
