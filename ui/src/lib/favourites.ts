/**
 * Favourites (card p2-18, across accounts since card ux-42, D56): one list
 * for the device of folders of any account and of unified views, pinned to
 * the top of the folder pane. A local setting in `localStorage`, read only
 * by the main window; nothing is sent to a server. A failed read gives no
 * favourites and a failed write keeps the choice until the app closes.
 */

import type { Mailbox } from "../bridge";
import type { UnifiedName } from "./unified.ts";

type StorageLike = Pick<Storage, "getItem" | "setItem"> & Partial<Pick<Storage, "removeItem">>;

/** A favourite: a folder of an account (local ids), or a unified view. */
export type Favourite = { account: number; folder: number } | { view: UnifiedName };

export const FAVOURITES_KEY = "favourites.v2";

const VIEWS: readonly string[] = ["inboxes", "unread", "flagged"];

/** The storage key of an account's list before D56. */
export function legacyFavouritesKey(accountId: number): string {
  return `favourites:${accountId}`;
}

function isInt(v: unknown): v is number {
  return typeof v === "number" && Number.isSafeInteger(v);
}

export function sameFavourite(a: Favourite, b: Favourite): boolean {
  if ("view" in a || "view" in b) return "view" in a && "view" in b && a.view === b.view;
  return a.account === b.account && a.folder === b.folder;
}

function clean(list: unknown): Favourite[] {
  if (!Array.isArray(list)) return [];
  const out: Favourite[] = [];
  for (const v of list) {
    let f: Favourite | null = null;
    if (v && typeof v === "object") {
      const o = v as Record<string, unknown>;
      if (typeof o.view === "string" && VIEWS.includes(o.view)) f = { view: o.view as UnifiedName };
      else if (isInt(o.account) && isInt(o.folder)) f = { account: o.account, folder: o.folder };
    }
    if (f && !out.some((x) => sameFavourite(x, f))) out.push(f);
  }
  return out;
}

/** The device's favourites in the order added. Unreadable or malformed values give an empty list. */
export function loadFavourites(storage: () => StorageLike): Favourite[] {
  try {
    const raw = storage().getItem(FAVOURITES_KEY);
    return raw === null ? [] : clean(JSON.parse(raw));
  } catch {
    return [];
  }
}

export function saveFavourites(storage: () => StorageLike, list: Favourite[]) {
  try {
    storage().setItem(FAVOURITES_KEY, JSON.stringify(list));
  } catch {
    // The choice then lasts until the app closes.
  }
}

/**
 * Joins the per-account lists of before D56 into the device list, once: in
 * the given account order, then removes the old keys. Does nothing when the
 * new list exists. Returns the list that applies.
 */
export function migrateFavourites(storage: () => StorageLike, accountIds: readonly number[]): Favourite[] {
  try {
    if (storage().getItem(FAVOURITES_KEY) !== null) return loadFavourites(storage);
  } catch {
    return [];
  }
  const joined: Favourite[] = [];
  for (const account of accountIds) {
    try {
      const raw = storage().getItem(legacyFavouritesKey(account));
      if (raw === null) continue;
      const ids: unknown = JSON.parse(raw);
      if (Array.isArray(ids)) for (const folder of ids) if (isInt(folder)) joined.push({ account, folder });
    } catch {
      // An unreadable old list is dropped.
    }
  }
  const list = clean(joined);
  saveFavourites(storage, list);
  for (const account of accountIds) {
    try {
      storage().removeItem?.(legacyFavouritesKey(account));
    } catch {
      // The old key stays; it is not read again.
    }
  }
  return list;
}

/** Adds the favourite when it is not in the list, removes it when it is. */
export function toggleFavourite(list: Favourite[], f: Favourite): Favourite[] {
  return list.some((x) => sameFavourite(x, f)) ? list.filter((x) => !sameFavourite(x, f)) : [...list, f];
}

export function isFavourite(list: readonly Favourite[], f: Favourite): boolean {
  return list.some((x) => sameFavourite(x, f));
}

/** The list without folders of accounts that no longer exist; the same list when nothing drops out. */
export function withoutRemovedAccounts(list: Favourite[], accountIds: readonly number[]): Favourite[] {
  const kept = list.filter((f) => "view" in f || accountIds.includes(f.account));
  return kept.length === list.length ? list : kept;
}

/** A favourite as shown: a folder with its account, or a unified view. */
export type ShownFavourite<A> = { account: A; folder: Mailbox } | { view: UnifiedName };

/**
 * The favourites to show, in list order. Folders that are not in the stored
 * folders of their account drop out; so do those of accounts outside `shown`
 * (the filter, D56) and, when `views` is false, view entries.
 */
export function shownFavourites<A extends { id: number }>(
  list: readonly Favourite[],
  shown: readonly A[],
  foldersOf: (accountId: number) => readonly Mailbox[],
  views: boolean,
): ShownFavourite<A>[] {
  return list.flatMap((f): ShownFavourite<A>[] => {
    if ("view" in f) return views ? [{ view: f.view }] : [];
    const account = shown.find((a) => a.id === f.account);
    const folder = account ? foldersOf(f.account).find((m) => m.id === f.folder) : undefined;
    return account && folder ? [{ account, folder }] : [];
  });
}
