/**
 * Folder and list housekeeping in the UI (card p4-19): the sort order of the
 * message list, saved searches, and the texts and checks of the folder
 * commands. The order and the saved searches are local settings kept in
 * `localStorage`, like favourites (lib/favourites.ts); nothing is sent to
 * the server. See "P4: folder and list housekeeping" in the architecture
 * document.
 */

import type { FolderDeletion, ListSort, Mailbox, SearchFilters, SortKey } from "../bridge";
import type { DatePreset } from "./searchFilters";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The sort choices in the order of the menu, with each key's natural direction first. */
export const SORT_CHOICES: readonly { key: SortKey; label: string; descending: boolean }[] = [
  { key: "date", label: "Date", descending: true },
  { key: "from", label: "From", descending: false },
  { key: "subject", label: "Subject", descending: false },
  { key: "size", label: "Size", descending: true },
  { key: "flagged", label: "Flag status", descending: true },
];

export const DEFAULT_SORT: Readonly<ListSort> = { key: "date", descending: true };

export const SORT_KEY = "listSort";

function isSortKey(value: unknown): value is SortKey {
  return SORT_CHOICES.some((c) => c.key === value);
}

/** The chosen order of the message list; newest first when none was chosen or it cannot be read. */
export function loadListSort(storage: () => StorageLike): ListSort {
  try {
    const raw = storage().getItem(SORT_KEY);
    if (raw === null) return { ...DEFAULT_SORT };
    const v: unknown = JSON.parse(raw);
    if (typeof v === "object" && v !== null) {
      const { key, descending } = v as Record<string, unknown>;
      if (isSortKey(key) && typeof descending === "boolean") return { key, descending };
    }
  } catch {
    // Fall through to the default.
  }
  return { ...DEFAULT_SORT };
}

export function saveListSort(storage: () => StorageLike, sort: ListSort) {
  try {
    storage().setItem(SORT_KEY, JSON.stringify(sort));
  } catch {
    // The choice then lasts until the app closes.
  }
}

/**
 * Choosing a key: the same key turns the direction round, another key starts
 * in its natural direction (newest, largest and flagged first; A to Z).
 */
export function chooseSort(current: ListSort, key: SortKey): ListSort {
  if (current.key === key) return { key, descending: !current.descending };
  const choice = SORT_CHOICES.find((c) => c.key === key);
  return { key, descending: choice?.descending ?? true };
}

/** The direction in words, for the menu and the header. */
export function directionLabel(sort: ListSort): string {
  switch (sort.key) {
    case "date":
      return sort.descending ? "Newest on top" : "Oldest on top";
    case "size":
      return sort.descending ? "Largest on top" : "Smallest on top";
    case "flagged":
      return sort.descending ? "Flagged on top" : "Flagged at the bottom";
    default:
      return sort.descending ? "Z to A" : "A to Z";
  }
}

/** Day groups make sense only in date order. */
export function groupsByDay(sort: ListSort): boolean {
  return sort.key === "date";
}

// ---- saved searches ---------------------------------------------------------

/** A named search shown in the folder pane. `date` replaces the filters' dates unless it is `custom`. */
export interface SavedSearch {
  id: string;
  name: string;
  text: string;
  filters: SearchFilters;
  date: DatePreset;
  /**
   * The search scope it was saved with (D68): `all` searches every account
   * where All accounts is offered; missing means This account, which is what
   * a search saved before scopes meant. Current folder is kept as This
   * account with the Folder filter.
   */
  scope?: "account" | "all";
}

/** The built-in Flagged search, which cannot be renamed or removed. */
export const FLAGGED: Readonly<SavedSearch> = {
  id: "flagged",
  name: "Flagged",
  text: "",
  filters: { flagged: true },
  date: "any",
};

/**
 * The built-in Unread Mail (card ux-28, D87): the account's unread mail outside
 * Junk, Deleted Items, Sent and Drafts. It is the Unread view of D50 narrowed
 * to one account, not a search, so it has no filters and opens as a view.
 */
export const UNREAD_MAIL: Readonly<SavedSearch> = {
  id: "unread-mail",
  name: "Unread Mail",
  text: "",
  filters: {},
  date: "any",
};

/** The built-in searches, in the order they are listed. */
const BUILT_IN_IDS: readonly string[] = [UNREAD_MAIL.id, FLAGGED.id];

export function isBuiltIn(s: Pick<SavedSearch, "id">): boolean {
  return BUILT_IN_IDS.includes(s.id);
}

export function savedSearchesKey(accountId: number): string {
  return `savedSearches:${accountId}`;
}

function valid(v: unknown): v is SavedSearch {
  if (typeof v !== "object" || v === null) return false;
  const s = v as Record<string, unknown>;
  return (
    typeof s.id === "string" &&
    typeof s.name === "string" &&
    typeof s.text === "string" &&
    typeof s.filters === "object" &&
    s.filters !== null &&
    typeof s.date === "string"
  );
}

/** The account's saved searches, Unread Mail and Flagged first. */
export function loadSavedSearches(storage: () => StorageLike, accountId: number): SavedSearch[] {
  let mine: SavedSearch[] = [];
  try {
    const raw = storage().getItem(savedSearchesKey(accountId));
    const list: unknown = raw === null ? [] : JSON.parse(raw);
    if (Array.isArray(list)) mine = list.filter(valid).filter((s) => !isBuiltIn(s));
  } catch {
    mine = [];
  }
  return [
    { ...UNREAD_MAIL, filters: {} },
    { ...FLAGGED, filters: { ...FLAGGED.filters } },
    ...mine,
  ];
}

export function saveSavedSearches(storage: () => StorageLike, accountId: number, list: SavedSearch[]) {
  try {
    storage().setItem(savedSearchesKey(accountId), JSON.stringify(list.filter((s) => !isBuiltIn(s))));
  } catch {
    // The list then lasts until the app closes.
  }
}

/**
 * A search to save: the text and filters as shown, without the dates of a
 * relative date choice (they are worked out again when it runs) and without
 * an empty field. `id` must be unique; the caller passes one.
 */
export function savedSearch(
  id: string,
  name: string,
  text: string,
  filters: SearchFilters,
  date: DatePreset,
  scope: "account" | "all" = "account",
): SavedSearch {
  const kept: SearchFilters = {};
  for (const [k, v] of Object.entries(filters) as [keyof SearchFilters, unknown][]) {
    if (v === null || v === undefined || v === false || v === "") continue;
    if ((k === "after" || k === "before") && date !== "custom") continue;
    (kept as Record<string, unknown>)[k] = v;
  }
  if (scope === "all") delete kept.mailboxId;
  const made: SavedSearch = { id, name: name.trim(), text: text.trim(), filters: kept, date };
  return scope === "all" ? { ...made, scope } : made;
}

/** Checks a name for a saved search against the others; null when it can be used. */
export function nameProblem(name: string, list: SavedSearch[], except: string | null = null): string | null {
  const n = name.trim();
  if (n === "") return "Enter a name for the search.";
  if (n.length > 100) return "Use up to 100 characters.";
  if (list.some((s) => s.id !== except && s.name.toLowerCase() === n.toLowerCase())) {
    return "A saved search with that name exists.";
  }
  return null;
}

// ---- folder commands ---------------------------------------------------------

/** Folders with a role cannot be renamed, moved or deleted. */
export function canEditFolder(m: Mailbox): boolean {
  // A shared folder may also be locked by its rights (cards p4-16, p4-17).
  return m.role === null && !m.readOnly && (m.rights == null || m.rights.includes("mayRename"));
}

/** Only Deleted Items and Junk can be emptied. */
export function canEmpty(m: Mailbox): boolean {
  return (m.role === "trash" || m.role === "junk") && !m.readOnly;
}

/** The ids of `id` and every folder under it. */
export function subtree(mailboxes: Mailbox[], id: number): Set<number> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const m of mailboxes) {
      if (m.parentId !== null && out.has(m.parentId) && !out.has(m.id)) {
        out.add(m.id);
        grew = true;
      }
    }
  }
  return out;
}

/** Whether a dragged folder may be dropped on `target` (null: the top level). */
export function canDropFolder(mailboxes: Mailbox[], folder: Mailbox, target: number | null): boolean {
  if (!canEditFolder(folder)) return false;
  if (target === folder.parentId) return false;
  return target === null || !subtree(mailboxes, folder.id).has(target);
}

/** The confirmation of Delete folder, as Outlook words it. */
export function deletionQuestion(name: string, how: FolderDeletion): { title: string; text: string; action: string } {
  return how === "deletedItems"
    ? {
        title: "Delete folder",
        text: `Move the folder “${name}” and everything in it to Deleted Items?`,
        action: "Delete",
      }
    : {
        title: "Delete folder permanently",
        text: `Permanently delete the folder “${name}” with all its messages and subfolders? This can't be undone.`,
        action: "Delete permanently",
      };
}

/** The confirmation of Empty folder, with the count from the last sync. */
export function emptyQuestion(m: Mailbox, subfolders: number): { title: string; text: string; action: string } {
  const count = m.total ?? 0;
  const items = count === 1 ? "1 message" : `${count} messages`;
  const folders = subfolders === 0 ? "" : subfolders === 1 ? " and 1 folder" : ` and ${subfolders} folders`;
  return {
    title: `Empty ${m.name}`,
    text: `Permanently delete ${items}${folders} in ${m.name}? This can't be undone.`,
    action: "Empty folder",
  };
}

/**
 * The Search folders section across accounts (card ux-42, D56): the saved
 * searches of the accounts shown, in their order, each with its account.
 * `hideBuiltIn` leaves out the built-in Unread Mail and Flagged of every
 * account, as the All accounts section's Unread and Flagged cover them.
 */
export function shownSearchFolders<A extends { id: number }>(
  shown: readonly A[],
  searchesOf: (accountId: number) => readonly SavedSearch[],
  hideBuiltIn: boolean,
): { account: A; search: SavedSearch }[] {
  return shown.flatMap((account) =>
    searchesOf(account.id)
      .filter((s) => !(hideBuiltIn && isBuiltIn(s)))
      .map((search) => ({ account, search })),
  );
}
