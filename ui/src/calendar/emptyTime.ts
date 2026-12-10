// Clicks, typing and the context menu on empty calendar time (card ux-117):
// the pure parts, shared by the time grid, its all-day row and the month view.

import { lengthText } from "./direct.ts";
import { SLOT, firstSlot, type Slot } from "./directKeys.ts";

/** Where a new event starts when only a day is known (Month, the all-day row's "New event"): 09:00, as a double-click on a month cell. */
export const DAY_EVENT_START = 9 * 60;

/** The slot a plain click selects: the half hour under the pointer, rounded down to :00 or :30. */
export function clickSlot(day: number, minutes: number): Slot {
  return firstSlot(day, minutes);
}

/**
 * The selection after a Shift+click: within one day it grows from the anchor
 * (the slot a plain click chose) to the half hour clicked, either way; on
 * another day only the day of the current selection changes, as ranges stay
 * within one day.
 */
export function shiftClickSlot(anchor: Slot | null, current: Slot | null, day: number, minutes: number): Slot {
  const hit = clickSlot(day, minutes);
  const from = anchor ?? current;
  if (!from) return hit;
  if (from.day !== day) return { ...(current ?? from), day };
  return { day, start: Math.min(from.start, hit.start), end: Math.max(from.end, hit.end) };
}

/** The pointer is inside the selected range (a right-click there keeps it). */
export function inSlot(slot: Slot | null, day: number, minutes: number): boolean {
  return slot !== null && slot.day === day && minutes >= slot.start && minutes < slot.end;
}

/** The days a click or Shift+click selects in the all-day row: from the anchor to the day clicked, either way. */
export function dayRange(anchor: number | null, day: number, shift: boolean): { anchor: number; first: number; last: number } {
  if (!shift || anchor === null) return { anchor: day, first: day, last: day };
  return { anchor, first: Math.min(anchor, day), last: Math.max(anchor, day) };
}

/** The hint inside a selected slot; a range shows its length too. */
export function slotHint(s: Slot): string {
  const n = s.end - s.start;
  return n > SLOT ? `Type to add an event · ${lengthText(n)}` : "Type to add an event";
}

/** A slot shorter than half an hour has no room for the hint. */
export const hintFits = (s: Slot) => s.end - s.start >= SLOT;

/** "10:00" from minutes into a day, on the viewer's clock. */
export function clock(minutes: number): string {
  return new Date(2000, 0, 1, 0, minutes).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

export type MenuPlace = "timed" | "allday" | "month";

export interface EmptyMenuRow {
  label: string;
  /** Which command: the caller maps it to an action. */
  command: "event" | "allday" | "meeting";
  /** The default row, run by Enter where the selection is (↩). */
  primary: boolean;
  /** Text after the label (Month: "09:00"). */
  note?: string;
}

export interface EmptyMenu {
  heading: string;
  rows: EmptyMenuRow[];
  disabled: boolean;
}

/**
 * The three rows of the menu on empty time and their heading (ce-slot-menu,
 * ce-range-menu, ce-allday, ce-month): the default command first. Read-only
 * calendars only: every row is disabled and the heading says why.
 */
export function emptyMenu(
  place: MenuPlace,
  o: { day: Date; lastDay?: Date; start?: number; end?: number; writable: boolean },
): EmptyMenu {
  const long = (d: Date) => d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
  const short = (d: Date) => d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  let heading = long(o.day);
  let rows: EmptyMenuRow[];
  if (place === "timed") {
    const start = o.start ?? 0;
    const end = o.end ?? start + SLOT;
    const range = end - start > SLOT;
    if (range) heading = `${short(o.day)} · ${clock(start)} – ${clock(end)}`;
    rows = [
      { label: range ? `New event ${clock(start)} – ${clock(end)}` : `New event at ${clock(start)}`, command: "event", primary: true },
      { label: "New all-day event", command: "allday", primary: false },
      { label: "New meeting", command: "meeting", primary: false },
    ];
  } else if (place === "allday") {
    if (o.lastDay && o.lastDay.getTime() !== o.day.getTime()) heading = `${short(o.day)} – ${short(o.lastDay)}`;
    rows = [
      { label: "New all-day event", command: "allday", primary: true },
      { label: `New event at ${clock(DAY_EVENT_START)}`, command: "event", primary: false },
      { label: "New meeting", command: "meeting", primary: false },
    ];
  } else {
    rows = [
      { label: "New event", command: "event", primary: true, note: clock(DAY_EVENT_START) },
      { label: "New all-day event", command: "allday", primary: false },
      { label: "New meeting", command: "meeting", primary: false },
    ];
  }
  if (!o.writable) heading = `${heading} · Read-only calendars`;
  return { heading, rows, disabled: !o.writable };
}

/** The month cell after an arrow key: a day left or right, a week up or down, kept inside the view. */
export function moveCell(cell: number, key: string, cells: number, columns = 7): number | null {
  const step = key === "ArrowLeft" ? -1 : key === "ArrowRight" ? 1 : key === "ArrowUp" ? -columns : key === "ArrowDown" ? columns : 0;
  if (step === 0) return null;
  return Math.min(Math.max(cell + step, 0), cells - 1);
}

/** A key that starts an event on the selection: Enter, or a printable character without Cmd, Ctrl or Option. */
export function startsEvent(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean }): boolean {
  return e.key === "Enter" || (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey);
}

/** Shift+F10 or the Menu key: the context menu of the selection. */
export const isMenuKey = (e: { key: string; shiftKey: boolean }) => e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey);
