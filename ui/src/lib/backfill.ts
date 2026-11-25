/**
 * The header backfill as the message list shows it (card ux-33, D49): a
 * progress row at the end of an incomplete folder instead of Load older.
 * See "Mail sync coverage" in docs/06-design-system.md.
 */
import type { Mailbox, MailCoverage } from "../bridge/types";

/** The screen reader hears the row's progress at most this often. */
export const ANNOUNCE_EVERY_MS = 60_000;

/** True when the folder's account fills it in the background (no Load older). */
export function backfills(mailbox: Mailbox | null): boolean {
  return Boolean(mailbox?.backfill);
}

/** Every message of the folder is in the store: nothing older to load or wait for. */
export function folderComplete(mailbox: Mailbox): boolean {
  return mailbox.backfill ? mailbox.backfill.done : mailbox.listComplete;
}

/**
 * The progress row is shown: the folder is filled in the background and not
 * complete yet. A folder the server reports empty shows its empty state.
 */
export function showsProgress(mailbox: Mailbox | null): boolean {
  return Boolean(mailbox?.backfill && !mailbox.backfill.done && mailbox.total !== 0);
}

const count = (n: number) => n.toLocaleString("en-US");

/** Stored messages as the row counts them: never more than the server's total. */
function shown(stored: number, total: number | null): number {
  return total === null ? stored : Math.min(stored, total);
}

/** The row's text. */
export function progressText(stored: number, total: number | null, offline: boolean): string {
  if (offline) return "Older messages download when you're back online.";
  return total === null
    ? `Downloading older messages… ${count(stored)}`
    : `Downloading older messages… ${count(shown(stored, total))} of ${count(total)}`;
}

/** How full the bar is, 0 to 100, or null when the server gave no total. */
export function progressPercent(stored: number, total: number | null): number | null {
  if (total === null) return null;
  if (total <= 0) return 100;
  return Math.floor((shown(stored, total) / total) * 100);
}

/**
 * The folders with one folder's coverage from a `mail-coverage` event; the
 * same array when the event is for a folder not in the list.
 */
export function withCoverage(mailboxes: Mailbox[], event: MailCoverage): Mailbox[] {
  const at = mailboxes.findIndex((m) => m.id === event.mailboxId);
  const old = mailboxes[at];
  if (!old) return mailboxes;
  const next = mailboxes.slice();
  next[at] = { ...old, total: event.total ?? old.total, backfill: { stored: event.stored, done: event.done } };
  return next;
}

/**
 * The text the row's live region holds: the previous one until a minute has
 * passed, so a screen reader is not told of every page.
 */
export function announced(
  previous: { text: string; at: number } | null,
  text: string,
  now: number,
): { text: string; at: number } {
  if (previous && previous.text !== text && now - previous.at < ANNOUNCE_EVERY_MS) return previous;
  if (previous && previous.text === text) return previous;
  return { text, at: now };
}
