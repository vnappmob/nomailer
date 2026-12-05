import type { EmailRow, SearchFilters, SearchTarget } from "../bridge";

/**
 * Search scope (card ux-42, slice 6, D68): where a search looks. See
 * "Slice 6: Search scope" in the architecture document.
 */
export type SearchScope = "folder" | "account" | "all";

export const SCOPE_LABELS: Record<SearchScope, string> = {
  folder: "Current folder",
  account: "This account",
  all: "All accounts",
};

/** What the window shows when a search starts, which decides the choices. */
export interface ScopeContext {
  /** The unified view shown, or null for a folder. */
  view: "inboxes" | "unread" | "flagged" | null;
  /** The folder shown (null in a view). */
  mailboxId: number | null;
  /** The account the window acts on. */
  accountId: number | null;
  /** All accounts is offered: the All accounts section is shown (D68). */
  allOffered: boolean;
  /** The view is one account's (Unread Mail, card ux-28, D87): the account it covers; absent for the views of every account. */
  viewOnly?: number | null;
}

/** The choices of the scope control, in its order. */
export function scopeChoices(ctx: ScopeContext): SearchScope[] {
  if (ctx.view !== null && ctx.viewOnly != null) return ["account"];
  if (ctx.view === "inboxes") return ["folder", "all"];
  if (ctx.view !== null) return ["all"];
  const choices: SearchScope[] = ctx.mailboxId === null ? ["account"] : ["folder", "account"];
  if (ctx.allOffered) choices.push("all");
  return choices;
}

/** Where a search starts: This account in a folder, All accounts in a view. */
export function defaultScope(ctx: ScopeContext): SearchScope {
  if (ctx.view !== null && ctx.viewOnly != null) return "account";
  return ctx.view !== null ? "all" : "account";
}

/** The scope that applies: the user's choice while it is offered, the default otherwise. */
export function effectiveScope(choice: SearchScope | null, ctx: ScopeContext): SearchScope {
  return choice !== null && scopeChoices(ctx).includes(choice) ? choice : defaultScope(ctx);
}

/**
 * The accounts and folders a search with `scope` looks in. `included` are
 * the accounts of the unified views, in order; `inboxOf` finds an account's
 * Inbox; `folderFilter` is the Folder filter, which narrows This account.
 */
export function scopeTargets(
  scope: SearchScope,
  ctx: ScopeContext,
  included: readonly number[],
  inboxOf: (accountId: number) => number | null,
  folderFilter: number | null | undefined,
): SearchTarget[] {
  if (ctx.view !== null && ctx.viewOnly != null) return [{ accountId: ctx.viewOnly, mailboxId: null }];
  if (ctx.view !== null) {
    if (scope === "folder" && ctx.view === "inboxes") {
      return included.flatMap((accountId) => {
        const inbox = inboxOf(accountId);
        return inbox === null ? [] : [{ accountId, mailboxId: inbox }];
      });
    }
    return included.map((accountId) => ({ accountId, mailboxId: null }));
  }
  if (scope === "all") return included.map((accountId) => ({ accountId, mailboxId: null }));
  if (ctx.accountId === null) return [];
  if (scope === "folder") return [{ accountId: ctx.accountId, mailboxId: ctx.mailboxId }];
  return [{ accountId: ctx.accountId, mailboxId: folderFilter ?? null }];
}

/** The filters sent for one target: its folder replaces the Folder filter (left as it is when they agree). */
export function targetFilters(filters: SearchFilters, target: SearchTarget): SearchFilters {
  if ((filters.mailboxId ?? null) === target.mailboxId) return filters;
  if (target.mailboxId !== null) return { ...filters, mailboxId: target.mailboxId };
  const { mailboxId: _dropped, ...rest } = filters;
  return rest;
}

/** The Folder filter applies only to This account (the scope names the folder otherwise). */
export function folderFilterShown(scope: SearchScope): boolean {
  return scope === "account";
}

/** The rows with their account, for a list across accounts. */
export function withAccount(rows: EmailRow[], accountId: number): EmailRow[] {
  return rows.map((r) => (r.accountId === undefined ? { ...r, accountId } : r));
}

/** Adds server results to those shown, without duplicates, newest first (local ids are unique across accounts). */
export function addResults(shown: EmailRow[], more: EmailRow[]): EmailRow[] {
  const ids = new Set(shown.map((e) => e.id));
  const merged = [...shown, ...more.filter((e) => !ids.has(e.id))];
  merged.sort((x, y) => (y.receivedAt ?? 0) - (x.receivedAt ?? 0));
  return merged;
}

/** "A", "A and B", "A, B and C". */
function joinNames(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/**
 * The note when servers could not be searched: the old wording for a search
 * of one account, the accounts' names for a search of several.
 */
export function serverFailedNote(failed: string[], searchedAccounts: number): string | null {
  if (failed.length === 0) return null;
  if (searchedAccounts <= 1) return "Showing messages on this computer only; the server could not be searched.";
  const plural = failed.length > 1;
  return `Showing messages on this computer only for ${joinNames(failed)}; ${plural ? "their servers" : "its server"} could not be searched.`;
}

/** The line under the results header: where the search looked. */
export function scopePhrase(scope: SearchScope, folderName: string | null, folderFilter: boolean, view: ScopeContext["view"]): string {
  if (scope === "all") return " in all accounts";
  if (scope === "folder") return view === "inboxes" ? " in All Inboxes" : folderName ? ` in ${folderName}` : "";
  return folderFilter ? "" : " in all folders";
}
