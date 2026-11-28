/**
 * The read-state filter of the message list (card ux-20, D57): its choices,
 * texts and the rule that keeps a row the user just changed in place. See
 * "Read-state filter of the message list" in docs/02-architecture.md. The
 * filtering itself is a condition of the store's list queries; nothing here
 * decides which messages match.
 */

import type { EmailRow, ReadFilter } from "../bridge";

export const READ_FILTERS: readonly { value: ReadFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "unread", label: "Unread" },
  { value: "read", label: "Read" },
];

/** The text of the header button: "Filter" while nothing is filtered, else the choice. */
export function filterButtonLabel(read: ReadFilter): string {
  return read === "all" ? "Filter" : (READ_FILTERS.find((f) => f.value === read)?.label ?? "Filter");
}

/** The button's accessible name, which also says what is chosen. */
export function filterAccessibleName(read: ReadFilter): string {
  return read === "all" ? "Filter: all messages" : `Filter: ${read}`;
}

/** The empty state of a filtered list, or null when the list is not filtered. */
export function emptyFiltered(read: ReadFilter): { title: string; text: string } | null {
  switch (read) {
    case "unread":
      return { title: "No unread messages", text: "Messages you have not read will appear here." };
    case "read":
      return { title: "No read messages", text: "Messages you have read will appear here." };
    default:
      return null;
  }
}

/** The note of a client that loads a folder as the user scrolls (the web client, D49 slice 5), while the folder is incomplete. */
export function incompleteNote(read: ReadFilter): string | null {
  return read === "all" ? null : `Showing ${read} messages loaded so far.`;
}

/**
 * The rows to show after a reload: `next` is what the store lists for the
 * filter now; a row in `held` that is no longer listed but was before stays
 * where it was, in the state the user gave it (read under Unread, unread
 * under Read), until it is released. Rows `held` does not name leave as the
 * store says.
 */
export function holdRows(previous: readonly EmailRow[], next: readonly EmailRow[], held: ReadonlySet<number>, read: ReadFilter): EmailRow[] {
  const result = [...next];
  if (read === "all" || held.size === 0) return result;
  const listed = new Set(next.map((r) => r.id));
  previous.forEach((row, index) => {
    if (!held.has(row.id) || listed.has(row.id)) return;
    const kept: EmailRow =
      read === "unread"
        ? { ...row, unread: false, ...(row.unreadCount === undefined ? {} : { unreadCount: 0 }) }
        : { ...row, unread: true, ...(row.unreadCount === undefined ? {} : { unreadCount: Math.max(1, row.unreadCount) }) };
    result.splice(Math.min(index, result.length), 0, kept);
  });
  return result;
}
