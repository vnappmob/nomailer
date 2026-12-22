/**
 * The filter of the message list (card ux-20, D57): its choices,
 * texts, and the messages kept in the list although the user changed their
 * read state (card ux-132, D114). See
 * "Read-state filter of the message list" in docs/02-architecture.md. The
 * filtering itself is a condition of the store's list queries; nothing here
 * decides which messages match.
 */

import type { EmailRow, ReadFilter } from "../bridge";

export const READ_FILTERS: readonly { value: ReadFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "unread", label: "Unread" },
  { value: "read", label: "Read" },
  { value: "flagged", label: "Flagged" },
  { value: "toMe", label: "To me" },
  { value: "attachments", label: "Has attachments" },
];

/** The text of the header button: "Filter" while nothing is filtered, else the choice. */
export function filterButtonLabel(read: ReadFilter): string {
  return read === "all" ? "Filter" : (READ_FILTERS.find((f) => f.value === read)?.label ?? "Filter");
}

/** The button's accessible name, which also says what is chosen. */
export function filterAccessibleName(read: ReadFilter): string {
  return read === "all" ? "Filter: all messages" : `Filter: ${filterButtonLabel(read).toLowerCase()}`;
}

/** The empty state of a filtered list, or null when the list is not filtered. */
export function emptyFiltered(read: ReadFilter): { title: string; text: string } | null {
  switch (read) {
    case "unread":
      return { title: "No unread messages", text: "Messages you have not read will appear here." };
    case "read":
      return { title: "No read messages", text: "Messages you have read will appear here." };
    case "flagged":
      return { title: "No flagged messages", text: "Messages you flag will appear here." };
    case "toMe":
      return { title: "No messages to you", text: "Messages with your address in To or Cc will appear here." };
    case "attachments":
      return { title: "No messages with attachments", text: "Messages with files attached will appear here." };
    default:
      return null;
  }
}

/** The note of a client that loads a folder as the user scrolls (the web client, D49 slice 5), while the folder is incomplete. */
export function incompleteNote(read: ReadFilter): string | null {
  switch (read) {
    case "all":
      return null;
    case "toMe":
      return "Showing messages to you loaded so far.";
    case "attachments":
      return "Showing messages with attachments loaded so far.";
    default:
      return `Showing ${read} messages loaded so far.`;
  }
}

/** The read state a list is about: the one its rows have, or null for a list of both. */
export type ListedState = "unread" | "read" | null;

/** What the open list shows by read state: a search with its Unread toggle on, the Unread view, or the filter. */
export function listedState(list: { searching: boolean; searchUnread: boolean; unreadView: boolean; filter: ReadFilter }): ListedState {
  if (list.searching) return list.searchUnread ? "unread" : null;
  if (list.unreadView) return "unread";
  return list.filter === "unread" || list.filter === "read" ? list.filter : null;
}

/**
 * The messages the user marked read (or unread, under Read) while the list
 * is open, each with the folders it was in (card ux-132, D114). Their ids go
 * to the store with the list's query, which lists them whatever their read
 * state as long as every other condition holds; so they keep their place, and
 * leave when they are deleted or moved.
 */
export type Held = Map<number, readonly number[]>;

/** Notes a change of read state: held if it would take the message out of the list, an ordinary row again if not. */
export function noteRead(held: Held, listed: ListedState, id: number, folders: readonly number[], read: boolean): void {
  if (listed === null) return;
  if ((listed === "unread") === read) held.set(id, folders);
  else held.delete(id);
}

/**
 * Releases the held messages that left a folder they were in, and returns
 * `rows` without them. For the Unread view, which spans folders: there the
 * store still lists a message that was moved to another folder.
 */
export function releaseMoved(held: Held, rows: EmailRow[]): EmailRow[] {
  return rows.filter((row) => {
    const { mailboxIds } = row;
    if (mailboxIds === undefined || held.get(row.id)?.every((f) => mailboxIds.includes(f)) !== false) return true;
    held.delete(row.id);
    return row.unread;
  });
}

/** Releases the held messages of a folder that was marked read as a whole. */
export function releaseFolder(held: Held, mailboxId: number): void {
  for (const [id, folders] of held) if (folders.includes(mailboxId)) held.delete(id);
}
