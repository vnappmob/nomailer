/**
 * Several accounts in one window (card ux-38, D50), slice 1: the order the
 * accounts are listed in, their colours, the rail's account icons and the
 * Mail badge. See "Multiple accounts in one window" in the architecture
 * document. Tested in `ui/tests/accounts.test.mjs`.
 */
import type { Account } from "../bridge";
import { paneOrder } from "./sharing.ts";

/** The fields these helpers read. */
type Listed = Pick<Account, "id" | "parentId"> & { colour?: number | null; inPane?: boolean };

/**
 * The user's own accounts, in the order the store lists them (slice 3 makes
 * that order the user's). Linked accounts are left out: they get no rail
 * icon and are not counted in the Mail badge (D50).
 */
export function ownAccounts<T extends Listed>(accounts: readonly T[]): T[] {
  return accounts.filter((a) => a.parentId == null);
}

/** The colours an account can have: `--cal-1` … `--cal-8`. */
export const ACCOUNT_COLOURS = [1, 2, 3, 4, 5, 6, 7, 8] as const;

/**
 * The colour token (1 to 8, `--cal-1` … `--cal-8`) of an account: the one
 * the user chose or the store assigned (slice 3), a local preference. An
 * account without a stored colour gets the palette entry of its place in
 * the order accounts were added, which is the order of their local ids.
 * Null with one account, where no colour is shown.
 */
export function accountColour(accounts: readonly Listed[], id: number): number | null {
  if (accounts.length < 2) return null;
  const stored = accounts.find((a) => a.id === id)?.colour;
  if (typeof stored === "number" && Number.isInteger(stored) && stored >= 1 && stored <= 8) return stored;
  const byAdded = [...accounts].sort((a, b) => a.id - b.id);
  const i = byAdded.findIndex((a) => a.id === id);
  return i < 0 ? null : (i % 8) + 1;
}

/** The names of the eight colours, for menus and the Settings page (the palette is the calendars'). */
export const COLOUR_NAMES = ["Teal", "Indigo", "Amber", "Rose", "Violet", "Blue", "Green", "Grey"] as const;

/**
 * The order after moving an account one place up or down among the user's
 * own accounts (linked accounts follow their parent, so they are not in it).
 * Returns the same order at either end.
 */
export function moveAccount(ownIds: readonly number[], id: number, by: -1 | 1): number[] {
  const i = ownIds.indexOf(id);
  const j = i + by;
  const next = [...ownIds];
  if (i < 0 || j < 0 || j >= next.length) return next;
  [next[i], next[j]] = [next[j] as number, next[i] as number];
  return next;
}

/**
 * What a screen reader hears after an account was moved with the keyboard in
 * Settings, Accounts: "Work moved to position 2 of 3." (`place` counts from 0).
 */
export function movedText(name: string, place: number, total: number): string {
  return `${name} moved to position ${place + 1} of ${total}.`;
}

/** The custom property `--acct` of an account's colour, or an empty string without one. */
export function accountColourStyle(accounts: readonly Listed[], id: number): string {
  const token = accountColour(accounts, id);
  return token === null ? "" : `--acct: var(--cal-${token});`;
}

/**
 * The letters on an account's rail icon: one for a one-word name, the first
 * letters of the first and last word otherwise. A name that is an address
 * (the default for a new account) uses its local part.
 */
export function accountInitials(a: Pick<Account, "name" | "username">): string {
  const name = a.name.includes("@") ? (a.name.split("@")[0] ?? "") : a.name;
  const words = name
    .replace(/[^\p{L}\p{N}\s]/gu, " ")
    .split(/\s+/)
    .filter((w) => w !== "");
  const first = Array.from(words[0] ?? "")[0] ?? "";
  if (first === "") return (Array.from(a.username)[0] ?? "?").toUpperCase();
  const last = words.length > 1 ? (Array.from(words[words.length - 1] ?? "")[0] ?? "") : "";
  return (first + last).toUpperCase();
}

/** The tooltip of an account icon: "<name> · <address>", or the address alone when that is the name. */
export function accountTitle(a: Pick<Account, "name" | "username">): string {
  return a.name === a.username || a.name.trim() === "" ? a.username : `${a.name} · ${a.username}`;
}

/**
 * The Mail badge (rail and Dock): the unread messages of every Inbox of the
 * user's own accounts, from the stored per-folder counts (D50).
 */
export function allInboxesUnread(accounts: readonly Listed[], inboxUnread: Readonly<Record<number, number>>): number {
  return ownAccounts(accounts).reduce((sum, a) => sum + (inboxUnread[a.id] ?? 0), 0);
}

/** A badge's text: the count up to 99, then "99+". */
export function badgeText(n: number): string {
  return n > 99 ? "99+" : String(n);
}

/**
 * Accounts grouped for the Calendar and Contacts lists: each own account
 * followed by the linked accounts reached through it, with `offers` saying
 * whether the account has any calendars (or address books). Accounts that
 * offer none get no group and are named in one line instead (D50).
 */
export interface Grouped<T> {
  shown: T[];
  without: T[];
}
export function groupByOffer<T extends Listed>(accounts: readonly T[], offers: (a: T) => boolean): Grouped<T> {
  const ordered = paneOrder([...accounts]);
  return { shown: ordered.filter(offers), without: ordered.filter((a) => !offers(a)) };
}

/** "Personal has no calendars on its server." / "Personal and Shop have no …" / "A, B and C have no …". */
export function withoutText(names: readonly string[], what: "calendars" | "address books"): string | null {
  if (names.length === 0) return null;
  const list =
    names.length === 1 ? names[0] : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  return names.length === 1 ? `${list} has no ${what} on its server.` : `${list} have no ${what} on their server.`;
}

/**
 * A new order of the own accounts after the icon of `moved` was dropped
 * before the icon of `before` (null: at the end). Returns the ids in order.
 */
export function reordered(ids: readonly number[], moved: number, before: number | null): number[] {
  if (moved === before) return [...ids];
  const rest = ids.filter((id) => id !== moved);
  const at = before === null ? rest.length : rest.indexOf(before);
  if (at < 0) return [...ids];
  return [...rest.slice(0, at), moved, ...rest.slice(at)];
}

// ---- Slice 2: every account in the folder pane ------------------------------

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The `localStorage` key of the folder pane's collapsed and expanded accounts. */
export const SECTIONS_KEY = "nomailer.accountSections";

/**
 * Which account sections of the folder pane the user collapsed (true) or
 * expanded (false); an account without an entry takes its default. A
 * preference of the device (D50), kept in `localStorage` like the
 * favourites: only the main window reads it.
 */
export type Sections = Readonly<Record<number, boolean>>;

export function loadSections(storage: () => StorageLike): Sections {
  try {
    const raw = storage().getItem(SECTIONS_KEY);
    if (raw === null) return {};
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return {};
    const out: Record<number, boolean> = {};
    for (const [k, v] of Object.entries(parsed)) {
      const id = Number(k);
      if (Number.isSafeInteger(id) && typeof v === "boolean") out[id] = v;
    }
    return out;
  } catch {
    return {};
  }
}

export function saveSections(storage: () => StorageLike, sections: Sections) {
  try {
    storage().setItem(SECTIONS_KEY, JSON.stringify(sections));
  } catch {
    // The choice then lasts until the app closes.
  }
}

/** Whether an account's section is collapsed: the user's choice, else expanded for an own account and collapsed for a linked one. */
export function isCollapsed(sections: Sections, a: Listed): boolean {
  return sections[a.id] ?? a.parentId != null;
}

/** The sections with one account collapsed or expanded. */
export function setCollapsed(sections: Sections, id: number, collapsed: boolean): Sections {
  return { ...sections, [id]: collapsed };
}

/**
 * Collapse other accounts (the rail icon's menu): every section but the
 * account's own collapses, its own expands. Linked accounts reached through
 * it keep their state.
 */
export function collapseOthers(sections: Sections, accounts: readonly Listed[], keep: number): Sections {
  const next: Record<number, boolean> = { ...sections };
  for (const a of accounts) {
    if (a.id === keep) next[a.id] = false;
    else if (a.parentId !== keep) next[a.id] = true;
  }
  return next;
}

/** An outbox item or refused change with the account it belongs to (the Outbox lists every account, D50). */
export type OfAccount<T> = T & { accountId: number };

/**
 * One list from each account's list, in the account order, each item
 * tagged with its account.
 */
export function mergeByAccount<T>(lists: readonly (readonly [number, readonly T[]])[]): OfAccount<T>[] {
  return lists.flatMap(([accountId, items]) => items.map((item) => ({ ...item, accountId })));
}

/** The Inbox unread count of each account from its stored folders. */
export function inboxUnreadOf(folders: Readonly<Record<number, readonly { role: string | null; unread: number | null }[]>>): Record<number, number> {
  const out: Record<number, number> = {};
  for (const [id, boxes] of Object.entries(folders)) out[Number(id)] = boxes.find((m) => m.role === "inbox")?.unread ?? 0;
  return out;
}

// ---- Slice 7: Collapse all and Show in folder pane (card ux-42, D88) ---------

/** Expands or collapses every one of `accounts` (the sections the pane shows) at once. */
export function setAllCollapsed(sections: Sections, accounts: readonly Listed[], collapsed: boolean): Sections {
  const next: Record<number, boolean> = { ...sections };
  for (const a of accounts) next[a.id] = collapsed;
  return next;
}

/** Whether Expand all (`collapsed` false) or Collapse all (true) would change a section; the menu item is dimmed when not. */
export function wouldChange(sections: Sections, accounts: readonly Listed[], collapsed: boolean): boolean {
  return accounts.some((a) => isCollapsed(sections, a) !== collapsed);
}

/** The user's own accounts switched off in the folder pane, in the order given. */
export function hiddenAccounts<T extends Listed>(accounts: readonly T[]): T[] {
  return ownAccounts(accounts).filter((a) => a.inPane === false);
}

/**
 * Whether an account's section is in the folder pane: not for an own account
 * the user hid, and not for a linked account whose parent is hidden (it goes
 * with the account it is reached through).
 */
export function sectionShown(accounts: readonly Listed[], a: Listed): boolean {
  if (a.parentId == null) return a.inPane !== false;
  const parent = accounts.find((x) => x.id === a.parentId);
  return parent === undefined || parent.inPane !== false;
}

/**
 * Whether "Hide from folder pane" is offered for an account: an own account
 * that is shown, while at least one other own account stays in the pane (the
 * pane never ends up without accounts), and with two or more own accounts.
 */
export function canHideAccount(accounts: readonly Listed[], id: number): boolean {
  const own = ownAccounts(accounts);
  const shown = own.filter((a) => a.inPane !== false);
  return own.length >= 2 && shown.length >= 2 && shown.some((a) => a.id === id);
}
