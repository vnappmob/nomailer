/**
 * The Reminders window's logic, without the DOM: the "Due in" text, the
 * snooze choices and when each snoozes until. Tested in
 * `ui/tests/reminders.test.mjs`.
 */

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** A snooze choice in the window's list. */
export interface SnoozeChoice {
  id: string;
  label: string;
  /** `after`: this long from now. `before`: this long before the event starts. */
  kind: "after" | "before";
  minutes: number;
}

export const SNOOZE_CHOICES: SnoozeChoice[] = [
  { id: "after-5", label: "5 minutes", kind: "after", minutes: 5 },
  { id: "after-10", label: "10 minutes", kind: "after", minutes: 10 },
  { id: "after-15", label: "15 minutes", kind: "after", minutes: 15 },
  { id: "after-60", label: "1 hour", kind: "after", minutes: 60 },
  { id: "after-240", label: "4 hours", kind: "after", minutes: 240 },
  { id: "after-1440", label: "1 day", kind: "after", minutes: 1440 },
  { id: "before-5", label: "5 minutes before start", kind: "before", minutes: 5 },
  { id: "before-0", label: "At start time", kind: "before", minutes: 0 },
];

/** The choice offered first, as in the design. */
export const DEFAULT_SNOOZE = "before-5";

function plural(n: number, unit: string): string {
  return `${n} ${unit}${n === 1 ? "" : "s"}`;
}

/** How far `ms` is, as "15 minutes", "2 hours" or "3 days" (rounded down; under a minute is "less than a minute"). */
export function span(ms: number): string {
  const t = Math.abs(ms);
  if (t < MINUTE) return "less than a minute";
  if (t < HOUR) return plural(Math.floor(t / MINUTE), "minute");
  if (t < DAY) return plural(Math.floor(t / HOUR), "hour");
  return plural(Math.floor(t / DAY), "day");
}

/** The "Due in" column: time until the event starts, or how long ago it did ("4 hours overdue"). */
export function dueIn(now: number, start: number): { text: string; overdue: boolean } {
  const left = start - now;
  if (left >= MINUTE) return { text: span(left), overdue: false };
  if (left > -MINUTE) return { text: "Now", overdue: false };
  return { text: `${span(left)} overdue`, overdue: true };
}

/**
 * When a snoozed reminder shows again, in milliseconds. A choice relative to
 * the start that is already in the past (the event started) falls back to
 * five minutes from now, so a snooze never comes due at once.
 */
export function snoozeUntil(choice: SnoozeChoice, now: number, start: number): number {
  if (choice.kind === "after") return now + choice.minutes * MINUTE;
  const at = start - choice.minutes * MINUTE;
  return at > now ? at : now + 5 * MINUTE;
}

/** The ids selected after a click on row `index`, with the usual modifier keys. */
export function select(
  selected: ReadonlySet<number>,
  index: number,
  anchor: number | null,
  mods: { shift: boolean; toggle: boolean },
): { selected: Set<number>; anchor: number } {
  if (mods.shift && anchor !== null) {
    const [from, to] = anchor < index ? [anchor, index] : [index, anchor];
    const out = mods.toggle ? new Set(selected) : new Set<number>();
    for (let i = from; i <= to; i++) out.add(i);
    return { selected: out, anchor };
  }
  if (mods.toggle) {
    const out = new Set(selected);
    if (out.has(index)) out.delete(index);
    else out.add(index);
    return { selected: out, anchor: index };
  }
  return { selected: new Set([index]), anchor: index };
}
