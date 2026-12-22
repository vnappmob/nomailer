import type { EmailRow } from "../bridge";

/** The most rows a shell answers in one request (`list_emails` and the like). */
export const MOST_ROWS = 500;

export interface Rows {
  rows: EmailRow[];
  /** The last page was full, so there may be more after it. */
  more: boolean;
}

/** Reads a page of a list: up to `limit` rows from `offset`. */
export type ReadPage = (offset: number, limit: number) => Promise<EmailRow[]>;

/**
 * The number of rows shown that the store is expected to list: all but the
 * `held` ones (`holdRows` in readFilter.ts), which it lists no more unless
 * `listed`, the rows it has answered so far, has them.
 */
export function storedRows(shown: readonly EmailRow[], held: ReadonlySet<number>, listed: ReadonlySet<number> = new Set()): number {
  return shown.length - shown.filter((e) => held.has(e.id) && !listed.has(e.id)).length;
}

/**
 * The first `wanted` rows of a list, read in pages a shell answers whole
 * (card ux-130). `wanted` is asked again before every page, with the rows
 * listed so far, since the list may have grown meanwhile. Null when `current` says that nobody waits for the
 * rows any more. Mail that arrives between two pages moves the rows on, so a
 * page can repeat some.
 */
export async function readPages(read: ReadPage, wanted: (listed: ReadonlySet<number>) => number, current: () => boolean): Promise<Rows | null> {
  const rows: EmailRow[] = [];
  const known = new Set<number>();
  let offset = 0;
  for (;;) {
    const limit = Math.min(MOST_ROWS, wanted(known) - offset);
    if (limit <= 0) return { rows, more: true };
    const page = await read(offset, limit);
    if (!current()) return null;
    offset += page.length;
    for (const row of page) {
      if (known.has(row.id)) continue;
      known.add(row.id);
      rows.push(row);
    }
    if (page.length < limit) return { rows, more: false };
  }
}

/** The rows after those in `shown`, `held` ones not counted: pages of `limit`, passing over any that only repeat them. */
export async function readMore(read: ReadPage, shown: readonly EmailRow[], held: ReadonlySet<number>, limit: number): Promise<Rows> {
  const known = new Set(shown.map((e) => e.id));
  for (let offset = storedRows(shown, held); ; offset += limit) {
    const page = await read(offset, limit);
    const rows = page.filter((e) => !known.has(e.id));
    const more = page.length === limit;
    if (rows.length > 0 || !more) return { rows, more };
  }
}
