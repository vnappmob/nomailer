import type { Account, LinkedSummary, SharePreset } from "../bridge";

/**
 * Shared folders, calendars and address books (cards p4-16, p4-17): texts
 * and ordering for the Share dialog, the folder pane and Settings. See
 * "Shared folders, calendars and delegation" in docs/06-design-system.md.
 */

export interface PresetChoice {
  value: SharePreset;
  label: string;
  /** One line on what the level allows. */
  hint: string;
}

/** Outlook's permission levels, in the order offered. */
export const PRESETS: PresetChoice[] = [
  { value: "reviewer", label: "Reviewer", hint: "Can read" },
  { value: "editor", label: "Editor", hint: "Can read and change" },
  { value: "owner", label: "Owner", hint: "Can read, change, delete and share" },
];

/** A preset's name; rights that match no preset are "Custom". */
export function presetLabel(preset: SharePreset | null): string {
  return PRESETS.find((p) => p.value === preset)?.label ?? "Custom";
}

/** What is being shared, for the dialog's title and its menu item. */
export type ShareKind = "folder" | "calendar" | "addressBook";

export function shareTitle(name: string): string {
  return `Share “${name}”`;
}

export function shareMenuLabel(kind: ShareKind): string {
  return kind === "folder" ? "Share folder…" : kind === "calendar" ? "Share calendar…" : "Share address book…";
}

/** Whether an account is another user's, shared with this user. */
export function isLinked(account: Pick<Account, "parentId">): boolean {
  return account.parentId != null;
}

/**
 * The accounts in the order the folder pane shows them: each account of the
 * user's own, followed by the linked accounts reached through it. A linked
 * account whose parent is missing comes last.
 */
export function paneOrder<T extends Pick<Account, "id" | "parentId">>(accounts: T[]): T[] {
  const own = accounts.filter((a) => a.parentId == null);
  const out: T[] = [];
  for (const a of own) {
    out.push(a, ...accounts.filter((l) => l.parentId === a.id));
  }
  for (const l of accounts) if (!out.includes(l)) out.push(l);
  return out;
}

function count(n: number, one: string, many: string): string | null {
  return n === 0 ? null : `${n} ${n === 1 ? one : many}`;
}

/** "3 folders, 1 calendar, 1 address book", or "Nothing yet" before a sync. */
export function summaryText(s: Pick<LinkedSummary, "folders" | "calendars" | "addressBooks">): string {
  const parts = [
    count(s.folders.length, "folder", "folders"),
    count(s.calendars.length, "calendar", "calendars"),
    count(s.addressBooks.length, "address book", "address books"),
  ].filter((p): p is string => p !== null);
  return parts.length > 0 ? parts.join(", ") : "Nothing yet; it appears after the next sync";
}

/** The sentence shown where a read-only folder refuses a change. */
export const READ_ONLY_FOLDER = "You can only read this folder";
