/**
 * The rows of Settings > Keyboard shortcuts (card ux-22), read from the same
 * table the key handlers use (`shortcuts.ts`), so the page cannot disagree
 * with what the keys do. Pure functions; the page only draws them.
 */

import { SHORTCUTS, bindingLabel, shortcutLabel, type Binding, type ShortcutAction } from "./shortcuts.ts";

export type ShortcutGroup = "Mail" | "Follow up" | "Navigation" | "Calendar" | "Compose";

/** The groups in page order, with the actions of each in table order. */
export const GROUP_OF: Record<ShortcutAction, ShortcutGroup> = {
  new: "Mail",
  reply: "Mail",
  replyAll: "Mail",
  forward: "Mail",
  markRead: "Mail",
  markUnread: "Mail",
  markAllRead: "Mail",
  moveTo: "Mail",
  delete: "Mail",
  deletePermanently: "Mail",
  undo: "Mail",
  contextMenu: "Mail",
  selectAll: "Mail",
  extendDown: "Mail",
  extendUp: "Mail",
  extendPageDown: "Mail",
  extendPageUp: "Mail",
  extendToEnd: "Mail",
  extendToStart: "Mail",
  expandAll: "Mail",
  collapseAll: "Mail",
  print: "Mail",
  openFile: "Mail",
  newFolder: "Mail",
  flag: "Follow up",
  followNoDate: "Follow up",
  followToday: "Follow up",
  followTomorrow: "Follow up",
  followThisWeek: "Follow up",
  followNextWeek: "Follow up",
  followUp: "Follow up",
  followReminder: "Follow up",
  followComplete: "Follow up",
  next: "Navigation",
  previous: "Navigation",
  search: "Navigation",
  sync: "Navigation",
  goToFolder: "Navigation",
  goInbox: "Navigation",
  goMail: "Navigation",
  goCalendar: "Navigation",
  goContacts: "Navigation",
  myDay: "Navigation",
  viewDay: "Calendar",
  viewWorkWeek: "Calendar",
  viewWeek: "Calendar",
  viewMonth: "Calendar",
  periodPrevious: "Calendar",
  periodNext: "Calendar",
  today: "Calendar",
  send: "Compose",
  addressBook: "Compose",
  saveDraft: "Compose",
  closeComposer: "Compose",
};

export const GROUPS: ShortcutGroup[] = ["Mail", "Follow up", "Navigation", "Calendar", "Compose"];

export interface ShortcutRow {
  action: ShortcutAction;
  label: string;
  group: ShortcutGroup;
  /** Key caps of the first binding on each platform; empty when the platform has none ("Not set"). */
  mac: string[];
  windows: string[];
  /** Other bindings, as text ("⌘U"), for a tooltip. */
  alsoMac: string[];
  alsoWindows: string[];
  note: string | undefined;
}

/** "⇧⌘T" -> ["⇧", "⌘", "T"]; "F9" stays one cap. */
export function macCaps(text: string): string[] {
  const m = /^([⌃⌥⇧⌘]*)(.*)$/u.exec(text);
  if (!m) return [text];
  return [...[...(m[1] ?? "")], ...(m[2] ? [m[2]] : [])];
}

const WINDOWS_CAPS: Record<string, string> = { Shift: "⇧", ArrowDown: "↓", ArrowUp: "↑", ArrowLeft: "←", ArrowRight: "→", Enter: "↩", Escape: "Esc" };

/** "Ctrl+Shift+R" -> ["Ctrl", "⇧", "R"], as the design draws Shift on Windows. */
export function windowsCaps(text: string): string[] {
  return text.split("+").map((p) => WINDOWS_CAPS[p] ?? p);
}

const others = (bindings: Binding[] | null, mac: boolean): string[] => (bindings ?? []).slice(1).map((b) => bindingLabel(b, mac));

export function shortcutRows(): ShortcutRow[] {
  const rows: ShortcutRow[] = [];
  for (const s of SHORTCUTS) {
    const mac = shortcutLabel(s.action, true);
    const win = shortcutLabel(s.action, false);
    rows.push({
      action: s.action,
      label: s.label,
      group: GROUP_OF[s.action],
      mac: mac ? macCaps(mac) : [],
      windows: win ? windowsCaps(win) : [],
      alsoMac: others(s.mac, true),
      alsoWindows: others(s.other, false),
      note: s.note,
    });
  }
  return rows;
}

const fold = (t: string) => t.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
/** Key text without spaces and plus signs, so "ctrl q", "Ctrl+Q" and "⌘T" all compare. */
const squash = (t: string) => fold(t).replace(/[\s+]/g, "");

/** The rows whose name or keys contain every word of the query; all rows for an empty query. */
export function filterRows(rows: ShortcutRow[], query: string): ShortcutRow[] {
  const q = query.trim();
  if (q === "") return rows;
  const words = fold(q).split(/\s+/).filter(Boolean);
  const squashed = squash(q);
  return rows.filter((r) => {
    const name = fold(r.label);
    const keys = [r.mac.join(""), r.windows.join(""), ...r.alsoMac, ...r.alsoWindows].map(squash);
    if (words.every((w) => name.includes(w))) return true;
    return keys.some((k) => k.includes(squashed)) || keys.some((k) => k.includes(squash(words.join(" "))));
  });
}
