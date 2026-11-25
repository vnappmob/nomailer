/**
 * Reading and showing dates and times in the design system's date and time
 * fields (design system, "Date and time fields"), without the DOM. Values are
 * the strings the native inputs used: `YYYY-MM-DD` and `HH:MM`. `locale` is
 * a BCP 47 tag; `undefined` means the user's own. Tested in
 * `ui/tests/dateInput.test.mjs`.
 */

const pad = (n: number) => String(n).padStart(2, "0");

/** `YYYY-MM-DD` of a local date. */
export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** The local date of a `YYYY-MM-DD` value, at noon so that no zone moves it; null if invalid. */
export function dateOf(value: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return null;
  return validDate(Number(m[1]), Number(m[2]), Number(m[3]));
}

function validDate(y: number, month: number, day: number): Date | null {
  if (month < 1 || month > 12 || day < 1 || day > 31 || y < 1000 || y > 9999) return null;
  const d = new Date(y, month - 1, day, 12);
  return d.getMonth() === month - 1 && d.getDate() === day ? d : null;
}

/** The field's text for a date: "Mon, 30 Nov 2026" (en-GB), "Mon, Nov 30, 2026" (en-US). */
export function formatDate(value: string, locale?: string): string {
  const d = dateOf(value);
  if (!d) return "";
  return d.toLocaleDateString(locale, { weekday: "short", day: "numeric", month: "short", year: "numeric" });
}

/** The order the locale writes a numeric date in, for example `["d", "m", "y"]`. */
export function numericOrder(locale?: string): ("d" | "m" | "y")[] {
  const parts = new Intl.DateTimeFormat(locale, { year: "numeric", month: "2-digit", day: "2-digit" }).formatToParts(
    new Date(2026, 10, 30, 12),
  );
  const order: ("d" | "m" | "y")[] = [];
  for (const p of parts) {
    if (p.type === "day") order.push("d");
    else if (p.type === "month") order.push("m");
    else if (p.type === "year") order.push("y");
  }
  return order.length === 3 ? order : ["y", "m", "d"];
}

/** An example of a typed date in the locale's numeric format, for hints and errors: "30/11/2026". */
export function dateExample(locale?: string): string {
  return new Intl.DateTimeFormat(locale, { year: "numeric", month: "2-digit", day: "2-digit" }).format(
    new Date(2026, 10, 30, 12),
  );
}

/** Month names (long and short, lower case) of the locale and of English, to month numbers. */
function monthNames(locale?: string): Map<string, number> {
  const names = new Map<string, number>();
  for (const loc of [locale, "en"]) {
    for (const style of ["long", "short"] as const) {
      const f = new Intl.DateTimeFormat(loc, { month: style });
      for (let m = 0; m < 12; m++) {
        const name = clean(f.format(new Date(2026, m, 1, 12)));
        if (name && !names.has(name)) names.set(name, m + 1);
      }
    }
  }
  // "sept" is a common short form that `Intl` does not give in every locale.
  if (!names.has("sept")) names.set("sept", 9);
  return names;
}

/** Weekday names (long and short) of the locale and of English, which a typed date may carry. */
function weekdayNames(locale?: string): Set<string> {
  const names = new Set<string>();
  for (const loc of [locale, "en"]) {
    for (const style of ["long", "short"] as const) {
      const f = new Intl.DateTimeFormat(loc, { weekday: style });
      for (let d = 0; d < 7; d++) names.add(clean(f.format(new Date(2026, 10, 23 + d, 12))));
    }
  }
  return names;
}

const clean = (s: string) => s.toLocaleLowerCase().replace(/\./g, "").trim();

const RELATIVE: Record<string, number> = { today: 0, tomorrow: 1, yesterday: -1 };

/**
 * Reads a typed date. `base` (a `YYYY-MM-DD` value, or today) gives the year
 * when the text has none, and `today` the day the relative words count from.
 * Returns the value, or null when the text cannot be read as a date.
 */
export function parseDate(text: string, opts: { locale?: string; base?: string; today?: Date } = {}): string | null {
  const today = opts.today ?? new Date();
  const raw = text.toLocaleLowerCase().trim();
  if (!raw) return null;
  if (raw in RELATIVE) {
    const d = new Date(today.getFullYear(), today.getMonth(), today.getDate() + (RELATIVE[raw] ?? 0), 12);
    return isoDate(d);
  }
  const iso = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(raw);
  if (iso) return done(validDate(Number(iso[1]), Number(iso[2]), Number(iso[3])));

  const months = monthNames(opts.locale);
  const weekdays = weekdayNames(opts.locale);
  const tokens = raw.split(/[\s,/.\-]+/u).filter(Boolean);
  const numbers: string[] = [];
  let month: number | null = null;
  let monthAt = -1;
  for (const t of tokens) {
    if (/^\d+$/.test(t)) {
      numbers.push(t);
      continue;
    }
    // "30th", "1st": a day with an English ordinal suffix.
    const ordinal = /^(\d{1,2})(st|nd|rd|th)$/.exec(t);
    if (ordinal?.[1]) {
      numbers.push(ordinal[1]);
      continue;
    }
    if (weekdays.has(t)) continue;
    const m = months.get(t) ?? prefixMonth(months, t);
    if (m === undefined || month !== null) return null;
    month = m;
    monthAt = numbers.length;
  }
  const baseYear = (dateOf(opts.base ?? "") ?? today).getFullYear();
  const year = (s: string | undefined) => {
    if (s === undefined) return baseYear;
    if (s.length === 2) return 2000 + Number(s);
    if (s.length === 4) return Number(s);
    return NaN;
  };

  if (month !== null) {
    // A month name: the day is the number next to it, the year the 4-digit (or remaining) one.
    if (numbers.length < 1 || numbers.length > 2) return null;
    let dayText: string | undefined;
    let yearText: string | undefined;
    if (numbers.length === 1) dayText = numbers[0];
    else if ((numbers[0] ?? "").length === 4) [yearText, dayText] = numbers;
    else if (monthAt === 0) [dayText, yearText] = numbers;
    else [dayText, yearText] = numbers;
    if (!dayText || dayText.length > 2) return null;
    return done(validDate(year(yearText), month, Number(dayText)));
  }

  // All numbers: in the locale's order, the year optional at the end it is written at.
  if (numbers.length === 1) {
    // "301126", "30112026": digits only, in the locale's order.
    const n = numbers[0] ?? "";
    if (n.length !== 6 && n.length !== 8) return null;
    const order = numericOrder(opts.locale);
    const sizes = { d: 2, m: 2, y: n.length === 6 ? 2 : 4 };
    const split: string[] = [];
    let at = 0;
    for (const part of order) {
      split.push(n.slice(at, at + sizes[part]));
      at += sizes[part];
    }
    return fromOrder(split, order, year);
  }
  if (numbers.length === 2 || numbers.length === 3) {
    if (numbers.length === 3 && (numbers[0] ?? "").length === 4) {
      return done(validDate(Number(numbers[0]), Number(numbers[1]), Number(numbers[2])));
    }
    const order = numericOrder(opts.locale).filter((p) => numbers.length === 3 || p !== "y");
    return fromOrder(numbers, order, year);
  }
  return null;
}

function prefixMonth(months: Map<string, number>, t: string): number | undefined {
  if (t.length < 3) return undefined;
  const found = new Set<number>();
  for (const [name, m] of months) if (name.startsWith(t)) found.add(m);
  return found.size === 1 ? [...found][0] : undefined;
}

function fromOrder(
  parts: string[],
  order: ("d" | "m" | "y")[],
  year: (s: string | undefined) => number,
): string | null {
  const get = (p: "d" | "m" | "y") => {
    const i = order.indexOf(p);
    return i < 0 ? undefined : parts[i];
  };
  const d = get("d");
  const m = get("m");
  if (!d || !m || d.length > 2 || m.length > 2) return null;
  return done(validDate(year(get("y")), Number(m), Number(d)));
}

const done = (d: Date | null) => (d ? isoDate(d) : null);

/** Whether the locale writes times on a 12-hour clock. */
export function uses12Hour(locale?: string): boolean {
  const cycle = new Intl.DateTimeFormat(locale, { hour: "numeric" }).resolvedOptions().hourCycle;
  return cycle === "h11" || cycle === "h12";
}

/** The field's text for a `HH:MM` value: "08:30" or "8:30 AM", by the locale's clock. */
export function formatTime(value: string, locale?: string): string {
  const m = /^(\d{2}):(\d{2})$/.exec(value);
  if (!m) return "";
  const d = new Date(2026, 10, 30, Number(m[1]), Number(m[2]));
  return d.toLocaleTimeString(locale, { hour: uses12Hour(locale) ? "numeric" : "2-digit", minute: "2-digit" });
}

/**
 * Reads a typed time: "8", "830", "0830", "8:30", "8.30", "20h30", "8:30 pm",
 * "8p". Without am or pm the hour is on the 24-hour clock. Returns `HH:MM`, or
 * null.
 */
export function parseTime(text: string): string | null {
  const raw = text.trim().toLowerCase().replace(/\s+/g, "").replace(/ /g, "");
  const m = /^(\d{1,4})(?:[:.h](\d{1,2}))?(am?|pm?|a\.m\.|p\.m\.)?$/.exec(raw);
  if (!m || !m[1]) return null;
  let hour: number;
  let minute: number;
  if (m[2] !== undefined) {
    if (m[1].length > 2) return null;
    hour = Number(m[1]);
    minute = Number(m[2]);
    if (m[2].length !== 2 && !(m[2].length === 1 && raw.includes("h"))) return null;
  } else if (m[1].length <= 2) {
    hour = Number(m[1]);
    minute = 0;
  } else {
    hour = Number(m[1].slice(0, -2));
    minute = Number(m[1].slice(-2));
  }
  const half = m[3]?.[0];
  if (half) {
    if (hour < 1 || hour > 12) return null;
    hour = (hour % 12) + (half === "p" ? 12 : 0);
  }
  if (hour > 23 || minute > 59) return null;
  return `${pad(hour)}:${pad(minute)}`;
}

/** The times the time field suggests: every `step` minutes from midnight. */
export function timeSuggestions(step = 15): string[] {
  const out: string[] = [];
  for (let m = 0; m < 24 * 60; m += step) out.push(`${pad(Math.floor(m / 60))}:${pad(m % 60)}`);
  return out;
}

/** The suggestion to show as current for a value: the value itself, or the last one before it. */
export function nearestSuggestion(value: string, suggestions: string[]): number {
  if (!suggestions.length) return -1;
  let best = 0;
  for (let i = 0; i < suggestions.length; i++) if ((suggestions[i] ?? "") <= value) best = i;
  return best;
}

/** Moves a `YYYY-MM-DD` value by `days`; an invalid value is returned unchanged. */
export function shiftDate(value: string, days: number): string {
  const d = dateOf(value);
  if (!d) return value;
  d.setDate(d.getDate() + days);
  return isoDate(d);
}
