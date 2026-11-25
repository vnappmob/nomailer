/**
 * Search filters and highlighting (card p2-20). The filters map one to one
 * onto the core's `SearchFilters`; the helpers here only prepare them from
 * what the filter row shows and mark the matches in results.
 */

import type { SearchFilters } from "../bridge";

export type DatePreset = "any" | "today" | "week" | "month" | "year" | "custom";

export const DATE_PRESETS: { value: DatePreset; label: string }[] = [
  { value: "any", label: "Any time" },
  { value: "today", label: "Today" },
  { value: "week", label: "Past 7 days" },
  { value: "month", label: "Past 30 days" },
  { value: "year", label: "Past year" },
  { value: "custom", label: "Custom range…" },
];

const DAY = 86400;

/** Midnight at the start of the local day of `date`, in seconds since the Unix epoch. */
function startOfDay(date: Date): number {
  return Math.floor(new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime() / 1000);
}

/**
 * The time range of a preset: from midnight of the first day. "Past 7 days"
 * counts today as the last of the seven. `custom` is read from the two date
 * inputs (`YYYY-MM-DD`, local days, both inclusive); an unparsable one is
 * left open.
 */
export function dateRange(
  preset: DatePreset,
  now: Date,
  from = "",
  to = "",
): { after: number | null; before: number | null } {
  const today = startOfDay(now);
  switch (preset) {
    case "any":
      return { after: null, before: null };
    case "today":
      return { after: today, before: null };
    case "week":
      return { after: today - 6 * DAY, before: null };
    case "month":
      return { after: today - 29 * DAY, before: null };
    case "year":
      return { after: today - 364 * DAY, before: null };
    case "custom": {
      const day = (value: string) => {
        const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
        if (!m) return null;
        return Math.floor(new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() / 1000);
      };
      const start = day(from);
      const end = day(to);
      // "Before" is exclusive, so the last day is included by going to the next midnight.
      return { after: start, before: end === null ? null : end + DAY };
    }
  }
}

/** True when any filter narrows the search. */
export function filtersActive(f: SearchFilters | undefined): boolean {
  if (!f) return false;
  return (
    (f.mailboxId ?? null) !== null ||
    (f.from ?? "").trim() !== "" ||
    f.hasAttachment === true ||
    f.unread === true ||
    (f.category ?? null) !== null ||
    (f.after ?? null) !== null ||
    (f.before ?? null) !== null
  );
}

/** Lower case without accents, so that the match is as forgiving as the index. */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

/**
 * The words of a search text, as the core's index reads them: runs of
 * letters and digits (punctuation separates words), each matched as a prefix.
 */
export function searchWords(text: string): string[] {
  return fold(text)
    .split(/[^\p{L}\p{N}]+/u)
    .filter((w) => w !== "")
    .slice(0, 10);
}

export interface Part {
  text: string;
  match: boolean;
}

/**
 * Splits `text` into parts, marking each word that starts with one of
 * `words` (from `searchWords`). Nothing to match gives a single plain part.
 */
export function highlight(text: string, words: string[]): Part[] {
  if (words.length === 0 || text === "") return [{ text, match: false }];
  const parts: Part[] = [];
  const add = (t: string, match: boolean) => {
    if (t === "") return;
    const last = parts[parts.length - 1];
    if (last && last.match === match) last.text += t;
    else parts.push({ text: t, match });
  };
  // Words are runs of letters and digits; everything between them is plain.
  for (const piece of text.split(/([\p{L}\p{N}]+)/u)) {
    const folded = fold(piece);
    const hit = /[\p{L}\p{N}]/u.test(piece) && words.some((w) => folded.startsWith(w));
    add(piece, hit);
  }
  return parts.length === 0 ? [{ text, match: false }] : parts;
}
