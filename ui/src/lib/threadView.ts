// Which messages of a conversation are expanded (ux-03, T2). See "Conversation"
// in docs/06-design-system.md for the rule and the reasoning.
//
// - A conversation of up to SHORT_THREAD messages opens with every message
//   expanded.
// - A longer one opens with the newest message and every unread message
//   expanded; read older messages are one-line summaries.
// - What the user expands or collapses by hand wins over the rule and is
//   remembered per conversation for the rest of the app session (in memory,
//   per window; it does not survive a restart).

import type { EmailRow } from "../bridge";

/** Conversations this long or shorter open fully expanded. */
export const SHORT_THREAD = 3;

/** How many conversations keep their hand-made expand state in memory. */
const REMEMBERED = 200;

/** A conversation's hand-made choices: message id → expanded. */
export type Overrides = ReadonlyMap<number, boolean>;

/**
 * The key of a conversation: its oldest message, which stays the same when
 * replies arrive (the list row's id is the newest message and changes).
 */
export function conversationKey(rows: readonly EmailRow[]): number | null {
  let key: number | null = null;
  for (const r of rows) if (key === null || r.id < key) key = r.id;
  return key;
}

/** The messages the rule expands, before the user's own choices. */
export function defaultExpanded(rows: readonly EmailRow[]): Set<number> {
  if (rows.length <= SHORT_THREAD) return new Set(rows.map((r) => r.id));
  const open = new Set(rows.filter((r) => r.unread).map((r) => r.id));
  const newest = rows[rows.length - 1];
  if (newest) open.add(newest.id);
  return open;
}

/** The expanded messages: the user's choices, then the rule. */
export function expandedSet(rows: readonly EmailRow[], overrides: Overrides): Set<number> {
  const rule = defaultExpanded(rows);
  return new Set(rows.filter((r) => overrides.get(r.id) ?? rule.has(r.id)).map((r) => r.id));
}

/**
 * The unread messages the view shows expanded when the conversation opens
 * (ux-58): these are marked read under the "Mark as read" setting. Collapsed
 * messages stay unread until they are expanded.
 */
export function unreadOnOpen(rows: readonly EmailRow[], overrides: Overrides): number[] {
  const open = expandedSet(rows, overrides);
  return rows.filter((r) => r.unread && open.has(r.id)).map((r) => r.id);
}

/** The message the view opens at: the first unread one, else the newest. */
export function openingMessage(rows: readonly EmailRow[]): number | null {
  return (rows.find((r) => r.unread) ?? rows[rows.length - 1])?.id ?? null;
}

const memory = new Map<number, Map<number, boolean>>();

/** The remembered choices for a conversation (a copy). */
export function recall(key: number | null): Map<number, boolean> {
  return new Map(key === null ? [] : (memory.get(key) ?? []));
}

/** Remembers a conversation's choices; the least recently used are dropped past REMEMBERED. */
export function remember(key: number | null, overrides: Overrides): void {
  if (key === null) return;
  memory.delete(key);
  if (overrides.size > 0) memory.set(key, new Map(overrides));
  while (memory.size > REMEMBERED) {
    const oldest = memory.keys().next().value;
    if (oldest === undefined) break;
    memory.delete(oldest);
  }
}

/** Forgets every conversation; for tests. */
export function forgetAll(): void {
  memory.clear();
}

/** Where a click on a message's header landed (card ux-46). */
export interface HeadClick {
  /** The message is expanded. */
  expanded: boolean;
  /** On a button, link or field inside the header, which handles the click itself. */
  onControl: boolean;
  /** On selectable header text (a name, an address, the date, the preview). */
  onText: boolean;
  /**
   * The click ends a drag (the pointer moved since it was pressed) or is the
   * second or third click of a double or triple click: the user is selecting
   * text.
   */
  selecting: boolean;
}

/** How far, in CSS pixels, the pointer may move between press and release for a click to still count as one. */
export const CLICK_SLOP = 4;

/**
 * Whether a click on a message's header expands or collapses it (card ux-46).
 * A click that ends a drag never does, so dragging to select text never
 * toggles, nor does a double or triple click. A collapsed message expands from a click anywhere on its line; an
 * expanded one collapses only from a click on the header's empty space, so
 * clicking or double-clicking its text selects it instead.
 */
export function headClickToggles(c: HeadClick): boolean {
  if (c.onControl || c.selecting) return false;
  return !c.expanded || !c.onText;
}

/** Expand all or Collapse all, as choices on every message. */
export function setAll(rows: readonly EmailRow[], open: boolean): Map<number, boolean> {
  return new Map(rows.map((r) => [r.id, open]));
}
