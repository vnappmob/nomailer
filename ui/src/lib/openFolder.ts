/**
 * "When a folder opens" (card ux-29): which message the reading pane shows
 * when a folder, a Search folder or a unified view opens with nothing
 * selected yet. The choice is a preference (`whenFolderOpens`); the message
 * a person last had open in each folder is remembered on this computer.
 *
 * Nothing here touches the network or the store: the caller passes the rows
 * of the list as shown and gets back the one to open, or none.
 */

export type WhenOpens = "newest" | "first" | "last" | "none";

/** The choices Settings offers, in the order shown, with the line under each. */
export const WHEN_OPENS_CHOICES: readonly { value: WhenOpens; label: string; hint: string }[] = [
  { value: "newest", label: "Show the newest message", hint: "The most recent message, whatever the sort order." },
  { value: "first", label: "Show the first message in the list", hint: "The top row, in the order the list is sorted." },
  {
    value: "last",
    label: "Show the message I had open there",
    hint: "The one you last read in that folder. The newest if there is none.",
  },
  { value: "none", label: "Don't show a message", hint: "The reading pane stays empty until you pick one." },
];

export const DEFAULT_WHEN_OPENS: WhenOpens = "newest";

/** A stored choice; anything that is not one of the four is the default. */
export function parseWhenOpens(raw: string | null): WhenOpens {
  return raw === "newest" || raw === "first" || raw === "last" || raw === "none" ? raw : DEFAULT_WHEN_OPENS;
}

export interface OpenRow {
  id: number;
  receivedAt: number | null;
}

export interface OpenContext {
  choice: WhenOpens;
  /** Whether the reading pane is on; with it off nothing opens by itself. */
  readingPane: boolean;
  /** The rows as the list shows them. */
  rows: readonly OpenRow[];
  /** More than one message is selected. */
  multiple: boolean;
  /** A search the person typed is shown (not a Search folder, which counts as a folder). */
  searching: boolean;
  /** Opening this folder's message would do something else, as in Drafts, where it opens the composer. */
  opensComposer: boolean;
  /** The message last open in this folder, from the memory. */
  remembered: number | null;
  /** The folder was already open earlier in this app run. */
  visitedThisRun: boolean;
}

/** The newest row by date received; the first of equals, so a list sorted newest first gives its top row. */
export function newestRow(rows: readonly OpenRow[]): OpenRow | null {
  let best: OpenRow | null = null;
  for (const r of rows) {
    if (best === null || (r.receivedAt ?? -Infinity) > (best.receivedAt ?? -Infinity)) best = r;
  }
  return best;
}

/**
 * The row to open when the folder opens, or null for none.
 *
 * Never one with the reading pane off, several messages selected, a typed
 * search shown, an empty list or a folder whose messages open as drafts.
 * "The message I had open there" is the remembered one if the list still
 * holds it, else the newest. The other two choices also return to the
 * remembered message when the folder was already open in this run.
 */
export function pickOnOpen(c: OpenContext): OpenRow | null {
  if (!c.readingPane || c.multiple || c.searching || c.opensComposer || c.rows.length === 0) return null;
  if (c.choice === "none") return null;
  const kept = c.remembered === null ? null : (c.rows.find((r) => r.id === c.remembered) ?? null);
  if (c.choice === "last" || c.visitedThisRun) {
    if (kept) return kept;
  }
  if (c.choice === "first") return c.rows[0] ?? null;
  return newestRow(c.rows);
}

/** The memory's key for a folder, a unified view or a Search folder. */
export const memoryKey = {
  mailbox: (id: number) => `m:${id}`,
  view: (name: string) => `v:${name}`,
  saved: (accountId: number, id: string) => `s:${accountId}:${id}`,
};

const MEMORY_KEY = "lastOpenedMessages";
/** The memory keeps the most recently used folders only. */
const MEMORY_LIMIT = 300;

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The remembered messages by folder key, oldest use first. */
export function loadLastOpened(storage: () => StorageLike): [string, number][] {
  try {
    const raw = storage().getItem(MEMORY_KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (e): e is [string, number] => Array.isArray(e) && typeof e[0] === "string" && typeof e[1] === "number",
    );
  } catch {
    return [];
  }
}

/** Remembers `id` for `key`, as the most recent entry; returns the new list. */
export function rememberOpened(
  storage: () => StorageLike,
  list: readonly [string, number][],
  key: string,
  id: number,
): [string, number][] {
  const next: [string, number][] = [...list.filter(([k]) => k !== key), [key, id]];
  while (next.length > MEMORY_LIMIT) next.shift();
  try {
    storage().setItem(MEMORY_KEY, JSON.stringify(next));
  } catch {
    // The memory then lasts until the app closes.
  }
  return next;
}
