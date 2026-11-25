/**
 * Send later and undo send (card p4-13): the presets of the Send menu, the
 * check of a custom time, and the words that describe a release time. Times
 * are the device's local time; the core takes seconds since the epoch.
 */

export interface SendPreset {
  id: string;
  label: string;
  /** The release time in milliseconds since the epoch. */
  at: number;
}

/** Seconds a release time must be ahead of now for the core to wait for it. */
export const MIN_AHEAD_SECONDS = 60;

function at(day: Date, hour: number): number {
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), hour, 0, 0, 0).getTime();
}

/**
 * The presets for `now`: tomorrow morning (08:00) and afternoon (13:00), and
 * Monday morning, left out when tomorrow already is Monday. With `limit`, the
 * most seconds ahead the server holds a message, presets beyond it are left
 * out.
 */
export function sendPresets(now: Date, limit: number | null = null): SendPreset[] {
  const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  const presets: SendPreset[] = [
    { id: "tomorrow-morning", label: "Tomorrow morning", at: at(tomorrow, 8) },
    { id: "tomorrow-afternoon", label: "Tomorrow afternoon", at: at(tomorrow, 13) },
  ];
  if (tomorrow.getDay() !== 1) {
    const toMonday = (8 - tomorrow.getDay()) % 7 || 7;
    const monday = new Date(tomorrow.getFullYear(), tomorrow.getMonth(), tomorrow.getDate() + toMonday);
    presets.push({ id: "monday-morning", label: "Monday morning", at: at(monday, 8) });
  }
  return limit === null ? presets : presets.filter((p) => (p.at - now.getTime()) / 1000 <= limit);
}

/** Why a custom time cannot be used, or null. `limit` is the server's longest hold in seconds, if it has one. */
export function customTimeProblem(at: number | null, now: Date, limit: number | null): string | null {
  if (at === null) return "Choose a date and a time.";
  const ahead = (at - now.getTime()) / 1000;
  if (ahead < MIN_AHEAD_SECONDS) return "Choose a time at least a minute from now.";
  if (limit !== null && ahead > limit) {
    const days = Math.floor(limit / 86_400);
    return days >= 1
      ? `This server sends messages up to ${days} ${days === 1 ? "day" : "days"} ahead.`
      : "This server cannot hold a message that long.";
  }
  return null;
}

const time = (d: Date) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

/** "today 14:30", "tomorrow 08:00", "Mon 24 Nov 08:00": a release time for a list or a notice. */
export function describeWhen(seconds: number, now: Date = new Date()): string {
  const d = new Date(seconds * 1000);
  const days = Math.round(
    (new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() -
      new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()) /
      86_400_000,
  );
  if (days === 0) return `today ${time(d)}`;
  if (days === 1) return `tomorrow ${time(d)}`;
  const date = d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  return `${date} ${time(d)}`;
}

/** The release time, in seconds, for a send now with an undo delay of `undoSeconds`; null for no delay. */
export function undoReleaseTime(undoSeconds: number, nowMs: number): number | null {
  return undoSeconds > 0 ? Math.floor(nowMs / 1000) + undoSeconds : null;
}

/** True while an outbox entry is a send waiting for its time that the user may still take back. */
export function isScheduled(item: { sending: boolean; sendAt: number | null; held: boolean }, nowMs: number): boolean {
  return item.sending && item.sendAt != null && (item.held || item.sendAt * 1000 > nowMs);
}
