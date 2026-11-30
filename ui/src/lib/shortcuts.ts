/**
 * The keyboard shortcuts, in one table. The handlers in `App.svelte` and
 * `Composer.svelte` ask `shortcutFor` which action an event is; nothing else
 * in the UI matches keys. The documentation table in
 * `docs/02-architecture.md` ("P2: keyboard shortcuts, drag and drop, context
 * menu") is written from this one.
 *
 * `mod` is Cmd on macOS and Ctrl elsewhere. A binding that is `null` for a
 * platform is not bound there, on purpose (see the notes).
 */

/** True on macOS, where Cmd is the modifier and some bindings differ. */
export const IS_MAC = /Mac|iPhone|iPad/.test(navigator.platform);

export type ShortcutAction =
  | "new"
  | "reply"
  | "replyAll"
  | "forward"
  | "send"
  | "sync"
  | "search"
  | "delete"
  | "markRead"
  | "markUnread"
  | "flag"
  | "moveTo"
  | "next"
  | "previous"
  | "contextMenu"
  | "goMail"
  | "goCalendar"
  | "goContacts"
  | "viewDay"
  | "viewWorkWeek"
  | "viewWeek"
  | "viewMonth"
  | "periodPrevious"
  | "periodNext"
  | "today"
  | "expandAll"
  | "collapseAll"
  | "openFile"
  | "print"
  | "selectAll"
  | "extendDown"
  | "extendUp"
  | "undo"
  | "deletePermanently"
  | "followUp"
  | "goToFolder"
  | "goInbox"
  | "saveDraft"
  | "addressBook"
  | "closeComposer"
  | "newFolder";

export interface Binding {
  /** `KeyboardEvent.key`, compared case-insensitively. */
  key: string;
  /** Cmd on macOS, Ctrl elsewhere. */
  mod?: boolean;
  shift?: boolean;
  /** Option on macOS, Alt elsewhere. */
  alt?: boolean;
}

export interface Shortcut {
  action: ShortcutAction;
  label: string;
  mac: Binding[] | null;
  other: Binding[] | null;
  /**
   * Compared against Microsoft's Outlook keyboard shortcut page for Windows
   * (classic and new Outlook, read 2026-11-23). The Outlook for Mac page
   * could not be read, so no macOS binding is verified.
   */
  verifiedAgainstOutlook: boolean;
  /** Why a binding differs from Outlook or is missing. */
  note?: string;
}

export const SHORTCUTS: Shortcut[] = [
  {
    action: "new",
    label: "New message",
    mac: [{ key: "n", mod: true }],
    other: [{ key: "n", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "reply",
    label: "Reply",
    mac: [{ key: "r", mod: true }],
    other: [{ key: "r", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "replyAll",
    label: "Reply all",
    mac: [{ key: "r", mod: true, shift: true }],
    other: [{ key: "r", mod: true, shift: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "forward",
    label: "Forward",
    mac: [{ key: "j", mod: true }],
    other: [{ key: "f", mod: true }],
    verifiedAgainstOutlook: false,
    note: "Cmd+F is Find on macOS, so Forward is Cmd+J there; Ctrl+F elsewhere.",
  },
  {
    action: "send",
    label: "Send (in the composer)",
    mac: [{ key: "Enter", mod: true }],
    other: [{ key: "Enter", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "sync",
    label: "Sync",
    mac: [{ key: "F9" }],
    other: [{ key: "F9" }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "search",
    label: "Search",
    mac: [{ key: "e", mod: true }],
    other: [{ key: "e", mod: true }, { key: "F3" }],
    verifiedAgainstOutlook: true,
    note: "Ctrl+E or F3 in classic Outlook for Windows. F3 is not bound on macOS, where it is Mission Control on most keyboards and the Outlook for Mac page could not be read.",
  },
  {
    action: "delete",
    label: "Delete",
    mac: [{ key: "Delete" }, { key: "Backspace" }],
    other: [{ key: "Delete" }, { key: "Backspace" }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "markRead",
    label: "Mark as read",
    mac: null,
    other: [{ key: "q", mod: true }],
    verifiedAgainstOutlook: false,
    note: "Cmd+Q quits on macOS, so it is not bound there; use the context menu or the Mark read button.",
  },
  {
    action: "markUnread",
    label: "Mark as unread",
    mac: [{ key: "u", mod: true }],
    other: [{ key: "u", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "flag",
    label: "Flag or clear flag",
    mac: [{ key: "Insert" }],
    other: [{ key: "Insert" }],
    verifiedAgainstOutlook: false,
    note: "Many Mac keyboards have no Insert key; use the context menu there.",
  },
  {
    action: "moveTo",
    label: "Move to folder",
    mac: [{ key: "v", mod: true, shift: true }],
    other: [{ key: "v", mod: true, shift: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "next",
    label: "Next message",
    mac: [{ key: "ArrowDown" }],
    other: [{ key: "ArrowDown" }, { key: ".", mod: true }],
    verifiedAgainstOutlook: false,
    note: "Ctrl+. is classic Outlook's next open message (ux-23). Not on macOS: Cmd+. is the system's Cancel, and the Outlook for Mac page could not be read.",
  },
  {
    action: "previous",
    label: "Previous message",
    mac: [{ key: "ArrowUp" }],
    other: [{ key: "ArrowUp" }, { key: ",", mod: true }],
    verifiedAgainstOutlook: false,
    note: "Ctrl+, is classic Outlook's previous message (ux-23), so Settings has no Ctrl+, key on Windows and Linux. Not on macOS: Cmd+, opens Settings.",
  },
  {
    action: "contextMenu",
    label: "Open the menu for the selected message",
    mac: [{ key: "F10", shift: true }, { key: "ContextMenu" }],
    other: [{ key: "F10", shift: true }, { key: "ContextMenu" }],
    verifiedAgainstOutlook: false,
    note: "The standard platform keys for a context menu, not an Outlook shortcut.",
  },
  {
    action: "goMail",
    label: "Go to Mail",
    mac: [{ key: "1", mod: true }],
    other: [{ key: "1", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "goCalendar",
    label: "Go to Calendar",
    mac: [{ key: "2", mod: true }],
    other: [{ key: "2", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "goContacts",
    label: "Go to Contacts",
    mac: [{ key: "3", mod: true }],
    other: [{ key: "3", mod: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "viewDay",
    label: "Calendar: Day view",
    mac: [{ key: "1", mod: true, alt: true }],
    other: [{ key: "1", mod: true, alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "viewWorkWeek",
    label: "Calendar: Work week view",
    mac: [{ key: "2", mod: true, alt: true }],
    other: [{ key: "2", mod: true, alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "viewWeek",
    label: "Calendar: Week view",
    mac: [{ key: "3", mod: true, alt: true }],
    other: [{ key: "3", mod: true, alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "viewMonth",
    label: "Calendar: Month view",
    mac: [{ key: "4", mod: true, alt: true }],
    other: [{ key: "4", mod: true, alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "periodPrevious",
    label: "Calendar: previous day, week or month",
    mac: [{ key: "ArrowLeft", alt: true }],
    other: [{ key: "ArrowLeft", alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "periodNext",
    label: "Calendar: next day, week or month",
    mac: [{ key: "ArrowRight", alt: true }],
    other: [{ key: "ArrowRight", alt: true }],
    verifiedAgainstOutlook: false,
  },
  {
    action: "today",
    label: "Calendar: go to today",
    mac: [{ key: "t", alt: true }],
    other: [{ key: "t", alt: true }],
    verifiedAgainstOutlook: false,
    note: "Not an Outlook shortcut; Outlook reaches Today through the ribbon.",
  },
  {
    action: "expandAll",
    label: "Conversation: expand all messages",
    mac: [{ key: ";" }],
    other: [{ key: ";" }],
    verifiedAgainstOutlook: false,
    note: "Gmail's key; Outlook has no documented shortcut for this (unverified).",
  },
  {
    action: "collapseAll",
    label: "Conversation: collapse all messages",
    mac: [{ key: ":", shift: true }],
    other: [{ key: ":", shift: true }],
    verifiedAgainstOutlook: false,
    note: "Gmail's key; Outlook has no documented shortcut for this (unverified).",
  },
  {
    action: "openFile",
    label: "Open a message file (.eml)",
    mac: [{ key: "o", mod: true }],
    other: [{ key: "o", mod: true }],
    verifiedAgainstOutlook: false,
    note: "The platform's Open key; Outlook opens files through File, Open.",
  },
  {
    action: "print",
    label: "Print the message or the calendar",
    mac: [{ key: "p", mod: true }],
    other: [{ key: "p", mod: true }],
    verifiedAgainstOutlook: false,
    note: "The platform's Print key.",
  },
  {
    action: "selectAll",
    label: "Select all messages (in the message list)",
    mac: [{ key: "a", mod: true }],
    other: [{ key: "a", mod: true }],
    verifiedAgainstOutlook: false,
    note: "The platform's Select All, applied to the list while the focus is in it; Microsoft's mail tables do not list it. Elsewhere it selects text.",
  },
  {
    action: "extendDown",
    label: "Extend the selection down",
    mac: [{ key: "ArrowDown", shift: true }],
    other: [{ key: "ArrowDown", shift: true }],
    verifiedAgainstOutlook: true,
  },
  {
    action: "extendUp",
    label: "Extend the selection up",
    mac: [{ key: "ArrowUp", shift: true }],
    other: [{ key: "ArrowUp", shift: true }],
    verifiedAgainstOutlook: true,
  },
  {
    action: "undo",
    label: "Undo the last move, delete, flag or read change",
    mac: [{ key: "z", mod: true }],
    other: [{ key: "z", mod: true }],
    verifiedAgainstOutlook: false,
    note: "New Outlook lists Ctrl+Z only among the text keys. In text fields and the composer it stays text undo.",
  },
  {
    action: "deletePermanently",
    label: "Delete permanently",
    mac: null,
    other: [{ key: "Delete", shift: true }],
    verifiedAgainstOutlook: true,
    note: "Shift+Delete in new Outlook for Windows. Not bound on macOS: the Outlook for Mac page could not be read; use the context menu in Deleted Items.",
  },
  {
    action: "followUp",
    label: "Follow up (custom date)",
    mac: null,
    other: [{ key: "g", mod: true, shift: true }],
    verifiedAgainstOutlook: true,
    note: "Classic Outlook's Ctrl+Shift+G. Not bound on macOS: the Outlook for Mac page could not be read.",
  },
  {
    action: "goToFolder",
    label: "Go to folder",
    mac: null,
    other: [{ key: "y", mod: true }],
    verifiedAgainstOutlook: true,
    note: "Ctrl+Y in classic and new Outlook for Windows. Not bound on macOS: the Outlook for Mac page could not be read.",
  },
  {
    action: "goInbox",
    label: "Go to the Inbox",
    mac: null,
    other: [{ key: "i", mod: true, shift: true }],
    verifiedAgainstOutlook: true,
    note: "Classic Outlook's Ctrl+Shift+I. Not bound on macOS: Cmd+Shift+I is unverified there and close to the developer tools' Option+Cmd+I.",
  },
  {
    action: "saveDraft",
    label: "Save the draft (in the composer)",
    mac: [{ key: "s", mod: true }],
    other: [{ key: "s", mod: true }],
    verifiedAgainstOutlook: true,
    note: "Classic Outlook's Ctrl+S (Save an item).",
  },
  {
    action: "addressBook",
    label: "Select recipients from the address book (in the composer)",
    mac: [{ key: "b", mod: true, shift: true }],
    other: [{ key: "b", mod: true, shift: true }],
    verifiedAgainstOutlook: false,
    note: "Outlook's Ctrl+Shift+B as given by the ux-14 audit; not confirmed against Microsoft's shortcut page (card ux-25). A browser may keep the key for itself in the web client.",
  },
  {
    action: "closeComposer",
    label: "Close the composer, keeping the draft",
    mac: [{ key: "Escape" }],
    other: [{ key: "Escape" }],
    verifiedAgainstOutlook: true,
    note: "New Outlook's Esc (Close a new message). A floating composer panel minimises instead.",
  },
  {
    action: "newFolder",
    label: "New folder (accounts whose folders are on this computer)",
    mac: [{ key: "n", mod: true, shift: true }],
    other: [{ key: "e", mod: true, shift: true }],
    verifiedAgainstOutlook: false,
    note: "Outlook's New Folder keys as the approved screen gives them (card p6-03, D74): Shift+Cmd+N in Outlook for Mac, Ctrl+Shift+E on Windows; not confirmed against Microsoft's shortcut pages.",
  },
];

function matches(b: Binding, e: KeyboardEvent, mac: boolean): boolean {
  const mod = mac ? e.metaKey : e.ctrlKey;
  // The other platform's modifier must not be down: Ctrl+Cmd+R is not Reply.
  const stray = mac ? e.ctrlKey : e.metaKey;
  if (stray || !!b.alt !== e.altKey) return false;
  if (!!b.mod !== mod) return false;
  if (!!b.shift !== e.shiftKey) return false;
  // Option changes the character on macOS (Option+T is "†"), so letters and
  // digits pressed with Alt are compared by their physical key.
  if (b.alt && /^[a-z0-9]$/i.test(b.key)) {
    const code = /\d/.test(b.key) ? `Digit${b.key}` : `Key${b.key.toUpperCase()}`;
    return e.code === code;
  }
  return e.key.toLowerCase() === b.key.toLowerCase();
}

/** The action a key event is bound to on this platform, or null. */
export function shortcutFor(e: KeyboardEvent, mac: boolean): ShortcutAction | null {
  for (const s of SHORTCUTS) {
    const bindings = mac ? s.mac : s.other;
    if (bindings?.some((b) => matches(b, e, mac))) return s.action;
  }
  return null;
}

const MAC_KEYS: Record<string, string> = {
  Delete: "⌫",
  Backspace: "⌫",
  Enter: "↩",
  ArrowDown: "↓",
  ArrowUp: "↑",
  ArrowLeft: "←",
  ArrowRight: "→",
  Escape: "⎋",
};

/** The first binding of an action as text for menus and tooltips: "⌘R", "Ctrl+Shift+R"; "" when unbound. */
export function shortcutLabel(action: ShortcutAction, mac: boolean): string {
  const s = SHORTCUTS.find((x) => x.action === action);
  const b = (mac ? s?.mac : s?.other)?.[0];
  if (!b) return "";
  const key = b.key.length === 1 ? b.key.toUpperCase() : (mac ? MAC_KEYS[b.key] : undefined) ?? b.key;
  if (mac) return `${b.alt ? "⌥" : ""}${b.mod ? "⌘" : ""}${b.shift ? "⇧" : ""}${key}`;
  return [b.mod ? "Ctrl" : "", b.alt ? "Alt" : "", b.shift ? "Shift" : "", key].filter(Boolean).join("+");
}
