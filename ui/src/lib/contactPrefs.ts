/**
 * How the contact list is ordered: by first name (the display name, as the
 * store returns it) or by last name. Per installation, in `localStorage`,
 * written by the Settings "Contacts" page and read by the Contacts module,
 * like the calendar preferences. The A to Z index follows the sort key.
 * Tested in `ui/tests/contacts.test.mjs`.
 */

import type { ContactRow } from "../bridge";

export type ContactSort = "first" | "last";

export const SORT_KEY = "contactsSortBy";
export const DEFAULT_SORT: ContactSort = "first";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

export function loadContactSort(storage: () => StorageLike): ContactSort {
  try {
    const v = storage().getItem(SORT_KEY);
    return v === "last" ? "last" : v === "first" ? "first" : DEFAULT_SORT;
  } catch {
    return DEFAULT_SORT;
  }
}

export function saveContactSort(storage: () => StorageLike, sort: ContactSort) {
  try {
    storage().setItem(SORT_KEY, sort);
  } catch {
    // The choice then lasts until the app closes.
  }
}

/**
 * The text a row is ordered and indexed by. By first name it is the display
 * name; by last name the surname, then the given name; a card without a
 * surname falls back to its display name so it still has a place.
 */
export function sortKey(row: Pick<ContactRow, "name" | "given" | "surname">, sort: ContactSort): string {
  if (sort === "first") return row.name.trim();
  const surname = row.surname.trim();
  if (surname === "") return row.name.trim();
  return `${surname} ${row.given.trim()}`.trim();
}

const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

/** The rows in order for `sort`; stable, and ties keep the list's own order. */
export function sortContacts<T extends Pick<ContactRow, "name" | "given" | "surname">>(rows: readonly T[], sort: ContactSort): T[] {
  return rows
    .map((row, i) => ({ row, i, key: sortKey(row, sort) }))
    .sort((a, b) => collator.compare(a.key, b.key) || a.i - b.i)
    .map((x) => x.row);
}

/** The index letter of a row: its sort key's first letter in upper case, or "#". */
export function indexLetter(key: string): string {
  const ch = Array.from(key.trim())[0]?.toLocaleUpperCase() ?? "#";
  return /\p{L}/u.test(ch) ? ch : "#";
}
