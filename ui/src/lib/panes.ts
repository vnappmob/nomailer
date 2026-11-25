/**
 * Widths of the resizable panes: the folder pane and the message list. The
 * reading pane takes the rest of the window. See "Layout" in
 * docs/06-design-system.md.
 *
 * The user's chosen widths (the preference) are kept as chosen; the widths
 * shown are fitted to the window each time it changes, so making the window
 * narrower and wider again returns to the chosen widths.
 */

export type Pane = "folders" | "list";

export interface PaneWidths {
  folders: number;
  list: number;
}

export interface PaneLimit {
  min: number;
  max: number;
  /** The default, in CSS pixels; the proportions of the design at a 1280 px window. */
  initial: number;
}

export const PANE_LIMITS: Readonly<Record<Pane, PaneLimit>> = {
  folders: { min: 180, max: 360, initial: 232 },
  list: { min: 280, max: 560, initial: 360 },
};

/** The reading pane is not made narrower than this while the other panes can shrink. */
export const READER_MIN = 400;

/** Keyboard step for the arrow keys, and the larger step with Shift. */
export const STEP = 16;
export const STEP_LARGE = 64;

/** localStorage key. A UI preference only; no mail data. */
export const STORAGE_KEY = "paneWidths";

export function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

export function defaultWidths(): PaneWidths {
  return { folders: PANE_LIMITS.folders.initial, list: PANE_LIMITS.list.initial };
}

/**
 * The widths to show in a window `available` pixels wide: each pane within its
 * limits, and, while the window is too narrow to leave the reading pane
 * READER_MIN, the message list shrinks first and then the folder pane, never
 * below their minimums.
 */
export function fitWidths(pref: PaneWidths, available: number): PaneWidths {
  let folders = clamp(pref.folders, PANE_LIMITS.folders.min, PANE_LIMITS.folders.max);
  let list = clamp(pref.list, PANE_LIMITS.list.min, PANE_LIMITS.list.max);
  let excess = folders + list + READER_MIN - available;
  if (excess > 0) {
    const fromList = Math.min(excess, list - PANE_LIMITS.list.min);
    list -= fromList;
    excess -= fromList;
    folders -= Math.min(excess, folders - PANE_LIMITS.folders.min);
  }
  return { folders, list };
}

/** The widest `pane` can be made in this window, given the other pane as shown. */
export function maxWidth(pane: Pane, shown: PaneWidths, available: number): number {
  const other = pane === "folders" ? shown.list : shown.folders;
  return clamp(available - other - READER_MIN, PANE_LIMITS[pane].min, PANE_LIMITS[pane].max);
}

/**
 * Sets `pane` to `width`, within its limits and the room the window leaves.
 * The other pane keeps the width it is shown at, which becomes its preference.
 */
export function resize(pref: PaneWidths, pane: Pane, width: number, available: number): PaneWidths {
  const shown = fitWidths(pref, available);
  const next = { ...shown };
  next[pane] = Math.round(clamp(width, PANE_LIMITS[pane].min, maxWidth(pane, shown, available)));
  return next;
}

/** Reads stored widths; anything missing or malformed falls back to the default. */
export function parseWidths(raw: string | null): PaneWidths {
  const widths = defaultWidths();
  if (raw === null) return widths;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return widths;
  }
  if (typeof value !== "object" || value === null) return widths;
  for (const pane of ["folders", "list"] as const) {
    const w = (value as Record<string, unknown>)[pane];
    if (typeof w === "number" && Number.isFinite(w)) {
      widths[pane] = Math.round(clamp(w, PANE_LIMITS[pane].min, PANE_LIMITS[pane].max));
    }
  }
  return widths;
}

type WidthStorage = Pick<Storage, "getItem" | "setItem">;

/** `storage` is a getter because reaching `localStorage` itself can throw. */
export function loadWidths(storage: () => WidthStorage): PaneWidths {
  try {
    return parseWidths(storage().getItem(STORAGE_KEY));
  } catch {
    return defaultWidths();
  }
}

export function saveWidths(storage: () => WidthStorage, widths: PaneWidths): void {
  try {
    storage().setItem(STORAGE_KEY, JSON.stringify(widths));
  } catch {
    // The widths then last until the app closes.
  }
}

/**
 * The message list's width when the folder pane is a flyout and takes no
 * room: the chosen width, narrowed while the window leaves the reading pane
 * less than READER_MIN.
 */
export function listWidthWithoutFolders(pref: PaneWidths, available: number): number {
  const chosen = clamp(pref.list, PANE_LIMITS.list.min, PANE_LIMITS.list.max);
  return Math.min(chosen, Math.max(PANE_LIMITS.list.min, available - READER_MIN));
}
