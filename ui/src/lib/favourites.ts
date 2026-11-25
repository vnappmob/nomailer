/**
 * Favourite folders (card p2-18): the folders an account's user pinned to the
 * top of the folder pane. They are a local setting kept per account in
 * `localStorage`, like the other preferences (lib/prefs.ts); nothing is sent
 * to the server. A failed read gives no favourites and a failed write keeps
 * the choice until the app closes.
 */

import type { Mailbox } from "../bridge";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The storage key of an account's favourites. */
export function favouritesKey(accountId: number): string {
  return `favourites:${accountId}`;
}

/** The favourite folder ids of the account, in the order they were added. */
export function loadFavourites(storage: () => StorageLike, accountId: number): number[] {
  try {
    const raw = storage().getItem(favouritesKey(accountId));
    if (raw === null) return [];
    const list: unknown = JSON.parse(raw);
    if (!Array.isArray(list)) return [];
    const ids = list.filter((v): v is number => typeof v === "number" && Number.isSafeInteger(v));
    return [...new Set(ids)];
  } catch {
    return [];
  }
}

export function saveFavourites(storage: () => StorageLike, accountId: number, ids: number[]) {
  try {
    storage().setItem(favouritesKey(accountId), JSON.stringify(ids));
  } catch {
    // The choice then lasts until the app closes.
  }
}

/** Adds the folder when it is not a favourite, removes it when it is. */
export function toggleFavourite(ids: number[], id: number): number[] {
  return ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id];
}

/** The favourites that still exist, as folders; a folder that was deleted drops out. */
export function favouriteFolders(ids: number[], mailboxes: Mailbox[]): Mailbox[] {
  const byId = new Map(mailboxes.map((m) => [m.id, m]));
  return ids.flatMap((id) => {
    const m = byId.get(id);
    return m ? [m] : [];
  });
}
