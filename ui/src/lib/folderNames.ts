/**
 * Display names of special folders (card ux-28, D87): a folder with a role is
 * shown under the name Outlook gives that role, whatever the server calls it.
 * Only the text shown changes; nothing is written to the server. The server's
 * own name stays in `serverName` for tooltips and for matching.
 */
import type { Mailbox, MailboxRole } from "../bridge/types";

/** The name shown for each role that has one. */
export const ROLE_NAMES: Readonly<Partial<Record<MailboxRole, string>>> = {
  inbox: "Inbox",
  drafts: "Drafts",
  sent: "Sent Items",
  archive: "Archive",
  junk: "Junk Email",
  trash: "Deleted Items",
};

/** The name shown for a role, or null when the folder keeps the server's name. */
export function roleName(role: MailboxRole | null): string | null {
  return role === null ? null : (ROLE_NAMES[role] ?? null);
}

/**
 * The folders of one account with their display names. One folder per role is
 * renamed (the first, in the list's order); a second folder with the same role
 * keeps the server's name. `serverName` is set only where the server's name
 * differs from the shown one by more than letter case.
 */
export function withDisplayNames(list: readonly Mailbox[]): Mailbox[] {
  const done = new Set<MailboxRole>();
  return list.map((m) => {
    const shown = roleName(m.role);
    if (shown === null || m.role === null || done.has(m.role)) return m;
    done.add(m.role);
    if (shown === m.name) return m;
    return shown.toLowerCase() === m.name.toLowerCase() ? { ...m, name: shown } : { ...m, name: shown, serverName: m.name };
  });
}

/**
 * The tooltip of a folder row: where the shown name comes from, or what tells
 * two folders with the same shown name apart. Null when there is nothing to add.
 */
export function folderHint(m: Mailbox, all: readonly Mailbox[]): string | null {
  if (m.serverName !== undefined) return `${m.name} · ${m.serverName} on the server`;
  if (m.role === null) {
    const n = m.name.toLowerCase();
    if (all.some((o) => o.id !== m.id && o.role !== null && o.name.toLowerCase() === n)) return `${m.name} · your folder`;
  }
  return null;
}

/** Whether a folder matches typed text by its shown name or the server's. */
export function folderNames(m: Pick<Mailbox, "name" | "serverName">): string[] {
  return m.serverName === undefined ? [m.name] : [m.name, m.serverName];
}
