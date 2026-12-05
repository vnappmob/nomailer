/**
 * The rail's account filter (card ux-47, D53): in Mail, exactly one of Mail
 * (every account) or one account icon is selected; an account narrows the
 * folder pane to that account and the linked accounts under it. The filter
 * lasts for the app run and survives a visit to Calendar or Contacts. See
 * "Rail account filter" in docs/02-architecture.md. Tested in
 * `ui/tests/railFilter.test.mjs`.
 */
import type { Account } from "../bridge";
import type { Module } from "./modules.ts";
import { paneOrder } from "./sharing.ts";
import { ownAccounts, sectionShown } from "./accounts.ts";

type Listed = Pick<Account, "id" | "parentId"> & { inPane?: boolean };

/** What the rail shows: the open module and the filtered account, or null for every account. */
export interface RailState {
  module: Module;
  filter: number | null;
}

/** A click on the rail: a module, or an account icon. */
export type RailTarget = Module | { account: number };

/** The rail after a click. */
export function railClick(state: RailState, target: RailTarget): RailState {
  if (typeof target === "object") return { module: "mail", filter: target.account };
  // Mail in Mail goes back to every account; from another module it returns to the filter.
  if (target === "mail") return { module: "mail", filter: state.module === "mail" ? null : state.filter };
  return { module: target, filter: state.filter };
}

/** The selected rail item: an account id while Mail is filtered, else the open module. */
export function railSelected(state: RailState): Module | number {
  return state.module === "mail" && state.filter !== null ? state.filter : state.module;
}

/** The filter that applies: null when its account is gone, linked, or the only own account. */
export function liveFilter(accounts: readonly Listed[], filter: number | null): number | null {
  if (filter === null) return null;
  const own = ownAccounts(accounts);
  if (own.length < 2 || !own.some((a) => a.id === filter)) return null;
  return filter;
}

/**
 * The accounts of the folder pane, in pane order: all of them but those the
 * user hid (card ux-42, D88), or the filtered one with its linked accounts,
 * hidden or not: filtering by an account shows it again for as long as the
 * filter lasts.
 */
export function paneAccounts<T extends Listed>(accounts: readonly T[], filter: number | null): T[] {
  const ordered = paneOrder([...accounts]);
  if (filter !== null) return ordered.filter((a) => a.id === filter || a.parentId === filter);
  return ordered.filter((a) => sectionShown(accounts, a));
}

/**
 * The filter after the window opened an account (`open`, null before any):
 * kept for the filtered account or a linked account under it, cleared for
 * any other, so the pane never hides the folder the window acts on.
 */
export function filterAfterOpen(accounts: readonly Listed[], filter: number | null, open: number | null): number | null {
  if (filter === null || open === null) return filter;
  const a = accounts.find((x) => x.id === open);
  const root = a?.parentId ?? open;
  return root === filter ? filter : null;
}
