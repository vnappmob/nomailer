/**
 * Keyboard selection in the message list and the last undoable action
 * (cards ux-16 and ux-17; "Keyboard" in `docs/06-design-system.md`). Pure, so
 * the rules are tested in Node.js; `App.svelte` applies the results.
 */

import type { Selection } from "./mailview";

/**
 * Cmd/Ctrl+A in the list: every loaded row, as the summary's "Select all"
 * does (rows not loaded yet are not selected). The anchor stays where it was,
 * else the open row, else the first row. `null` when there are fewer than two
 * rows, which is not a multiple selection.
 */
export function selectAllRows(order: readonly number[], selection: Selection, current: number | null): Selection | null {
  if (order.length < 2) return null;
  const anchor = [selection.anchor, current].find((id) => id !== null && id !== undefined && order.includes(id)) ?? order[0]!;
  return { ids: [...order], anchor };
}

/**
 * Shift+Down or Shift+Up: the range from the anchor to the row after (or
 * before) the moving end, like a Shift-click on that row. The moving end is
 * the end of the selection away from the anchor; with no selection it is the
 * open row, which becomes the anchor. Returns the new selection and the row
 * the moving end is now on (to scroll to), or `null` at the end of the list
 * or with no row to start from. A range of one row means: open that row.
 *
 * `steps` moves the end further: a page of rows for Shift+Page Up and Page
 * Down, `Infinity` for Shift+Home and End (card ux-109); it stops at the
 * first or last loaded row.
 */
export function extendSelection(
  order: readonly number[],
  selection: Selection,
  current: number | null,
  dir: 1 | -1,
  steps = 1,
): { selection: Selection; lead: number } | null {
  let anchor: number | null;
  let lead: number | null;
  if (selection.ids.length > 0) {
    anchor = selection.anchor !== null && selection.ids.includes(selection.anchor) ? selection.anchor : selection.ids[0]!;
    const first = selection.ids[0]!;
    const last = selection.ids[selection.ids.length - 1]!;
    lead = anchor === first ? last : first;
  } else {
    anchor = current ?? selection.anchor;
    lead = anchor;
  }
  if (anchor === null || lead === null) return null;
  const from = order.indexOf(anchor);
  const at = order.indexOf(lead);
  if (from < 0 || at < 0) return null;
  const to = Math.min(Math.max(at + dir * Math.max(1, steps), 0), order.length - 1);
  if (to === at) return null;
  const [a, b] = [Math.min(from, to), Math.max(from, to)];
  return { selection: { ids: order.slice(a, b + 1), anchor, last: order[to]! }, lead: order[to]! };
}

/**
 * How long the last undoable action stays on Cmd/Ctrl+Z after it was done:
 * 60 seconds, or until another undoable action replaces it, whichever comes
 * first. The notice with the Undo button hides earlier.
 */
export const UNDO_KEEP_MS = 60_000;

export interface LastUndo {
  /** What was done, as the notice said it ("Message deleted"). */
  text: string;
  /** When it was done, in milliseconds since the epoch. */
  at: number;
  run: () => void;
}

/** The action Cmd/Ctrl+Z undoes now, or null when there is none or it is too old. */
export function undoable(last: LastUndo | null, now: number): LastUndo | null {
  if (!last) return null;
  return now - last.at <= UNDO_KEEP_MS ? last : null;
}

/**
 * The row to open after rows leave the list (card ux-49): the first row
 * below the last removed one, else the nearest remaining row above it, as
 * Outlook does. `null` when nothing is left. Ids not in `order` are
 * ignored; with none in it, nothing is chosen.
 */
export function nextAfterRemoval(order: readonly number[], removed: Iterable<number>): number | null {
  const gone = new Set(removed);
  const at = order.map((id, i) => (gone.has(id) ? i : -1)).filter((i) => i >= 0);
  if (at.length === 0) return null;
  const last = at[at.length - 1]!;
  const below = order.slice(last + 1).find((id) => !gone.has(id));
  if (below !== undefined) return below;
  return order.slice(0, last).reverse().find((id) => !gone.has(id)) ?? null;
}

/**
 * How long the arrow keys must rest before the highlighted row's body is
 * opened (card ux-49): the highlight moves at once, the reading pane follows.
 */
export const STEP_OPEN_MS = 100;
