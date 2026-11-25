/**
 * Logic of the scheduling assistant (P3): placing busy periods on a day,
 * the merged "All attendees" row, moving the event to a clicked slot, and
 * converting between an event's own clock and instants. Pure functions, so
 * they are unit tested; see "P3: sending invitations and free/busy" in the
 * architecture document.
 */

import type { BusyPeriod } from "../bridge";

/** The hours the assistant shows, on the viewer's clock. */
export const FIRST_HOUR = 7;
export const LAST_HOUR = 19;

/** The offset of `zone` from UTC at instant `t` (milliseconds), from the platform's zone data. */
export function zoneOffset(zone: string, t: number): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: zone,
    hourCycle: "h23",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  }).formatToParts(new Date(t));
  const n = (type: string) => Number(parts.find((p) => p.type === type)?.value ?? 0);
  const asUtc = Date.UTC(n("year"), n("month") - 1, n("day"), n("hour") % 24, n("minute"), n("second"));
  return asUtc - Math.floor(t / 1000) * 1000;
}

function civilUtc(local: string): number {
  const [date = "1970-01-01", time = "00:00:00"] = local.split("T");
  const [y = 1970, mo = 1, d = 1] = date.split("-").map(Number);
  const [h = 0, mi = 0, s = 0] = time.split(":").map(Number);
  return Date.UTC(y, mo - 1, d, h, mi, s);
}

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

/**
 * The instant (milliseconds) of a local date-time `YYYY-MM-DDTHH:MM:SS` on
 * `zone`'s clock; `null` reads it on the viewer's (the platform's) clock.
 */
export function instantOf(local: string, zone: string | null): number {
  if (!zone) {
    const [date, time = "00:00:00"] = local.split("T");
    return new Date(`${date}T${time}`).getTime();
  }
  const guess = civilUtc(local);
  const first = guess - zoneOffset(zone, guess);
  return guess - zoneOffset(zone, first);
}

/** The local date-time of instant `t` on `zone`'s clock (the viewer's when `null`). */
export function localIn(t: number, zone: string | null): string {
  const shifted = zone ? new Date(t + zoneOffset(zone, t)) : null;
  const d = shifted ?? new Date(t);
  const [y, mo, da, h, mi, s]: [number, number, number, number, number, number] = shifted
    ? [d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()]
    : [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()];
  return `${String(y).padStart(4, "0")}-${pad(mo)}-${pad(da)}T${pad(h)}:${pad(mi)}:${pad(s)}`;
}

/** A block of a row, as fractions of the shown hours (0 to 1). */
export interface Block {
  left: number;
  width: number;
  status: string;
}

/** The part of `[start, end)` inside the shown hours of the day starting at `dayStart`, as a block; null when outside. */
export function place(start: number, end: number, dayStart: number): Omit<Block, "status"> | null {
  const from = dayStart + FIRST_HOUR * 3_600_000;
  const until = dayStart + LAST_HOUR * 3_600_000;
  const a = Math.max(start, from);
  const b = Math.min(end, until);
  if (b <= a) return null;
  const span = until - from;
  return { left: (a - from) / span, width: (b - a) / span };
}

/** The busy periods of one row as blocks of the day. */
export function blocks(busy: BusyPeriod[], dayStart: number): Block[] {
  return busy.flatMap((p) => {
    const at = place(p.start, p.end, dayStart);
    return at ? [{ ...at, status: p.status }] : [];
  });
}

const WEIGHT: Record<string, number> = { tentative: 1, confirmed: 2, unavailable: 3 };

/**
 * The "All attendees" row: the union of the rows' busy periods. Where they
 * overlap, the strongest status wins (out of office, then busy, then
 * tentative).
 */
export function mergeBusy(rows: BusyPeriod[][]): BusyPeriod[] {
  const all = rows.flat();
  const cuts = [...new Set(all.flatMap((p) => [p.start, p.end]))].sort((a, b) => a - b);
  const out: BusyPeriod[] = [];
  for (let i = 0; i + 1 < cuts.length; i++) {
    const a = cuts[i] ?? 0;
    const b = cuts[i + 1] ?? a;
    const covering = all.filter((p) => p.start <= a && p.end >= b);
    if (covering.length === 0) continue;
    const status = covering.reduce((s, p) => ((WEIGHT[p.status] ?? 2) > (WEIGHT[s] ?? 2) ? p.status : s), "tentative");
    const last = out[out.length - 1];
    if (last && last.end === a && last.status === status) last.end = b;
    else out.push({ start: a, end: b, status });
  }
  return out;
}

/** True when `[start, end)` overlaps a busy (not tentative) period of `busy`. */
export function conflicts(busy: BusyPeriod[], start: number, end: number): boolean {
  return busy.some((p) => p.status !== "tentative" && p.start < end && p.end > start);
}

/**
 * The new start when the user clicks at fraction `x` (0 to 1) of the shown
 * hours: rounded down to the half hour, on the day starting at `dayStart`.
 */
export function slotAt(x: number, dayStart: number): number {
  const minutes = FIRST_HOUR * 60 + Math.max(0, Math.min(1, x)) * (LAST_HOUR - FIRST_HOUR) * 60;
  return dayStart + Math.floor(minutes / 30) * 30 * 60_000;
}
