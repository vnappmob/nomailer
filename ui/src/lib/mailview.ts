/**
 * Pure logic of the mail view: the window breakpoints, multiple selection
 * and the "mark as read after N seconds" rule. See "Message list and reading
 * pane" in docs/06-design-system.md.
 */

import type { MarkReadDelay, ReadingPane } from "./prefs";

/** Below this window width the folder pane becomes a flyout. */
export const FLYOUT_BELOW = 1100;
/** Below this window width one pane is shown at a time, with a Back button. */
export const SINGLE_BELOW = 860;

export interface ViewMode {
  /** The folder pane is a flyout opened from a button. */
  flyout: boolean;
  /** The list or the reading pane fills the window; the other is behind Back. */
  single: boolean;
  /** Where the reading pane sits when both panes show. */
  reader: ReadingPane;
}

/** The layout for a window `width` pixels wide and the user's reading-pane choice. */
export function viewMode(width: number, pane: ReadingPane): ViewMode {
  const narrow = width > 0 && width < SINGLE_BELOW;
  return {
    flyout: width > 0 && width < FLYOUT_BELOW,
    single: narrow || pane === "off",
    reader: pane,
  };
}

/** What a click on a row asks for. */
export interface ClickKeys {
  /** Cmd on macOS, Ctrl elsewhere. */
  toggle: boolean;
  shift: boolean;
}

export interface Selection {
  /** Ids of the selected rows, in list order. */
  ids: number[];
  /** The row a Shift-click extends from. */
  anchor: number | null;
  /**
   * The row the user added last (Cmd-click, the end of a Shift-click or
   * Shift+arrow), shown in full by the selection pane (ux-50). Missing when
   * nothing says which, as after Select all.
   */
  last?: number | null;
}

/**
 * The selection after a click on `clicked`. A plain click is not handled
 * here (it opens the row and clears the selection): the result is `null`.
 * `current` is the open row, which joins a selection started by Cmd or Shift.
 */
export function clickSelection(
  order: readonly number[],
  selection: Selection,
  current: number | null,
  clicked: number,
  keys: ClickKeys,
): Selection | null {
  if (!keys.toggle && !keys.shift) return null;
  const base = selection.ids.length > 0 ? selection.ids : current !== null ? [current] : [];
  if (keys.shift) {
    const from = order.indexOf(selection.anchor ?? current ?? clicked);
    const to = order.indexOf(clicked);
    if (to < 0) return null;
    const [a, b] = from < 0 ? [to, to] : [Math.min(from, to), Math.max(from, to)];
    return { ids: order.slice(a, b + 1), anchor: selection.anchor ?? current ?? clicked, last: clicked };
  }
  const has = base.includes(clicked);
  const next = has ? base.filter((id) => id !== clicked) : [...base, clicked];
  const set = new Set(next);
  // Taking a row out keeps the row shown before, unless it was this one.
  const last = has ? (selection.last !== clicked ? (selection.last ?? null) : null) : clicked;
  return { ids: order.filter((id) => set.has(id)), anchor: clicked, last };
}

/**
 * The selected row the selection pane shows in full (ux-50): the row added
 * last, else the anchor, else the first selected row in list order.
 */
export function shownInSelection(selection: Selection): number | null {
  const { ids, last, anchor } = selection;
  if (last != null && ids.includes(last)) return last;
  if (anchor !== null && ids.includes(anchor)) return anchor;
  return ids[0] ?? null;
}

/** The cards the selection pane stacks under the shown row: at most `cap`, in list order, and how many more there are. */
export function stackOf<T extends { id: number }>(rows: readonly T[], shown: number | null, cap = STACK_CAP): { cards: T[]; more: number } {
  const others = rows.filter((r) => r.id !== shown);
  return { cards: others.slice(0, cap), more: Math.max(0, others.length - cap) };
}

/** How many cards the selection pane draws before "and n more" (ux-50). */
export const STACK_CAP = 5;

/** Whether the selection should replace the reading pane with the summary. */
export function isMulti(selection: Selection): boolean {
  return selection.ids.length >= 2;
}

/** What to do about marking an opened message as read. */
export type ReadPlan = { kind: "now" } | { kind: "after"; ms: number } | { kind: "never" };

export function readPlan(delay: MarkReadDelay): ReadPlan {
  if (delay < 0) return { kind: "never" };
  if (delay === 0) return { kind: "now" };
  return { kind: "after", ms: delay * 1000 };
}

/** What the message list shows when it has no rows (ux-01; "Empty and loading states" in docs/06). */
export interface EmptyList {
  icon: "mail" | "compose" | "send" | "archive" | "trash" | "search" | "move";
  title: string;
  text: string;
}

/**
 * The empty state of a folder, by its role, or of a search. `search` is the
 * searched text ("" when only filters are set), or null for a folder.
 */
export function emptyList(folder: { name: string; role: string | null } | null, search: string | null): EmptyList {
  if (search !== null) {
    return search === ""
      ? { icon: "search", title: "No results", text: "No messages on this computer match the filters. Change or clear the filters." }
      : {
          icon: "search",
          title: "No results",
          text: `Nothing matches “${search}”. Check the spelling, try other words or change the filters.`,
        };
  }
  const title = `Nothing in ${folder?.name ?? "this folder"}`;
  switch (folder?.role) {
    case "inbox":
      return { icon: "mail", title, text: "New mail shows up here." };
    case "drafts":
      return { icon: "compose", title, text: "Messages you start and don't send yet are kept here." };
    case "sent":
      return { icon: "send", title, text: "Messages you send are kept here." };
    case "archive":
      return { icon: "archive", title, text: "Messages you archive are kept here." };
    case "trash":
      return { icon: "trash", title, text: "Messages you delete stay here until you delete them again." };
    case "junk":
      return { icon: "trash", title, text: "Messages marked as junk are kept here." };
    default:
      return { icon: "move", title, text: "Drag messages here, or use Move to." };
  }
}
