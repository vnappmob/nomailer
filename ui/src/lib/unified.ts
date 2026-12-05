/**
 * Unified views across accounts (card ux-38, slice 4, D50): All Inboxes,
 * Unread and Flagged in the folder pane's "All accounts" section. The views
 * are defined by folder role and keyword only and read the local store; see
 * "Unified views" in docs/02-architecture.md.
 */
import type { Account, EmailRow } from "../bridge";
import { ownAccounts } from "./accounts.ts";

export type UnifiedName = "inboxes" | "unread" | "flagged";

export interface UnifiedViewDef {
  name: UnifiedName;
  label: string;
  icon: "inboxes" | "unread" | "flag";
}

/** The section's rows, in the order of the design. */
export const UNIFIED_VIEWS: readonly UnifiedViewDef[] = [
  { name: "inboxes", label: "All Inboxes", icon: "inboxes" },
  { name: "unread", label: "Unread", icon: "unread" },
  { name: "flagged", label: "Flagged", icon: "flag" },
];

export function viewLabel(name: UnifiedName): string {
  return UNIFIED_VIEWS.find((v) => v.name === name)?.label ?? "";
}

type Listed = Pick<Account, "id" | "parentId">;

/**
 * The accounts a unified view covers, in the account order: the user's own
 * accounts. Linked accounts (shared mailboxes) are left out by default, so
 * a team mailbox does not flood the views; including one per account is
 * not built yet.
 */
export function unifiedAccounts(accounts: readonly Listed[]): number[] {
  return ownAccounts(accounts).map((a) => a.id);
}

/** The "All accounts" section shows with two or more of the user's own accounts. */
export function showsUnified(accounts: readonly Listed[]): boolean {
  return unifiedAccounts(accounts).length >= 2;
}

interface Folder {
  id: number;
  role: string | null;
  unread: number | null;
}

/** Roles whose mail Unread leaves out. */
export const NOT_UNREAD_ROLES = new Set(["junk", "trash", "sent", "drafts"]);

/**
 * The counts the section shows, from the stored per-folder counts of the
 * included accounts: All Inboxes adds up their Inboxes, Unread every
 * folder outside Junk, Deleted Items, Sent and Drafts (a message in two
 * folders counts twice, as the design accepts). Flagged shows none.
 */
export function unifiedCounts(
  folders: Readonly<Record<number, readonly Folder[]>>,
  included: readonly number[],
): { inboxes: number; unread: number } {
  let inboxes = 0;
  let unread = 0;
  for (const id of included) {
    for (const f of folders[id] ?? []) {
      const n = f.unread ?? 0;
      if (f.role === "inbox") inboxes += n;
      if (!NOT_UNREAD_ROLES.has(f.role ?? "")) unread += n;
    }
  }
  return { inboxes, unread };
}

/** The accounts the rows come from, each once, in the order first seen. */
export function accountsOf(rows: readonly Pick<EmailRow, "accountId">[]): number[] {
  const seen: number[] = [];
  for (const r of rows) if (r.accountId !== undefined && !seen.includes(r.accountId)) seen.push(r.accountId);
  return seen;
}

/** The folder of `role` in the account's stored folders, or null. */
export function folderWithRole(
  folders: Readonly<Record<number, readonly Folder[]>>,
  account: number,
  role: string,
): number | null {
  return folders[account]?.find((f) => f.role === role)?.id ?? null;
}

/** Why Move to is not offered for a selection from several accounts. */
export const MOVE_ONE_ACCOUNT = "Select messages from one account to move them";

export interface ArchivePlan<R> {
  /** Rows that can go, each with its own account's Archive folder. */
  moves: { row: R; to: number }[];
  /** Rows whose account has no Archive folder; they stay. */
  stayed: R[];
  /** What to tell the user about the rows that stayed, or null. */
  note: string | null;
}

/**
 * Archive across accounts: each row goes to its own account's Archive
 * folder; rows of an account without one stay and are reported.
 */
export function archivePlan<R extends Pick<EmailRow, "accountId">>(
  rows: readonly R[],
  archiveOf: (account: number | undefined) => number | null,
  nameOf: (account: number) => string,
): ArchivePlan<R> {
  const moves: { row: R; to: number }[] = [];
  const stayed: R[] = [];
  for (const row of rows) {
    const to = archiveOf(row.accountId);
    if (to === null) stayed.push(row);
    else moves.push({ row, to });
  }
  if (stayed.length === 0) return { moves, stayed, note: null };
  const names = accountsOf(stayed).map(nameOf);
  const n = stayed.length;
  const who = names.length === 0 ? "this account has" : names.length === 1 ? `${names[0]} has` : `${listNames(names)} have`;
  return {
    moves,
    stayed,
    note: `${n} ${n === 1 ? "message" : "messages"} stayed: ${who} no Archive folder.`,
  };
}

/** "A", "A and B", "A, B and C". */
export function listNames(names: readonly string[]): string {
  if (names.length < 2) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The empty state of a view. */
export function emptyView(name: UnifiedName, oneAccount = false): { icon: "mail" | "read" | "flag"; title: string; text: string } {
  switch (name) {
    case "inboxes":
      return { icon: "mail", title: "Nothing in All Inboxes", text: "New mail of every account shows up here." };
    case "unread":
      return { icon: "read", title: "No unread messages", text: oneAccount ? "Messages you haven't read in this account show up here." : "Messages you haven't read, in any account, show up here." };
    case "flagged":
      return { icon: "flag", title: "No flagged messages", text: "Flag a message in any account to keep it here." };
  }
}
