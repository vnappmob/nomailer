// Which mail commands of the macOS menu bar apply to the main window's state
// (ux-06; "Mail and Message menus" in docs/02-architecture.md). The shell
// enables exactly these and disables the rest.

import type { ShortcutAction } from "./shortcuts";

/** The actions of the File, Mail, Message and View menus, in the order of `menu.rs`. */
export const MENU_ACTIONS = [
  "new",
  "sync",
  "reply",
  "replyAll",
  "forward",
  "markRead",
  "markUnread",
  "flag",
  "moveTo",
  "delete",
  "openFile",
  "print",
  "myDay",
] as const satisfies readonly ShortcutAction[];

export type MenuAction = (typeof MENU_ACTIONS)[number];

export function isMenuAction(action: string): action is MenuAction {
  return (MENU_ACTIONS as readonly string[]).includes(action);
}

export interface MenuInputs {
  /** An account is open. */
  account: boolean;
  /** The Mail module is open. */
  mail: boolean;
  /** A composer is open in the reading pane; message commands wait until it closes. */
  composing: boolean;
  /** The one selected message, if any: whether it (or its conversation) is unread. */
  selected: { unread: boolean } | null;
  /** The rows of a multiple selection (two or more), else empty. */
  multi: { unread: boolean }[];
  /** Delete applies to a multiple selection (not in Deleted Items or Drafts). */
  canDeleteMany: boolean;
  /** Something can be printed: the selected message in Mail, the shown view in Calendar. */
  printable: boolean;
}

/** The menu actions that apply, in menu order. */
export function menuState(s: MenuInputs): MenuAction[] {
  if (!s.account) return [];
  // New Message only in Mail: Calendar and Contacts take Cmd+N for their own
  // New event and New contact, and a key the page leaves alone (in the event
  // editor, say) would otherwise reach the menu and start a message.
  const on = new Set<MenuAction>(["sync", "openFile"]);
  if (s.printable) on.add("print");
  if (s.mail) on.add("new");
  // View > My Day (card ux-118): the pane belongs to Mail.
  if (s.mail) on.add("myDay");
  if (s.mail && !s.composing) {
    if (s.multi.length >= 2) {
      if (s.multi.some((r) => r.unread)) on.add("markRead");
      if (s.multi.some((r) => !r.unread)) on.add("markUnread");
      on.add("flag");
      on.add("moveTo");
      if (s.canDeleteMany) on.add("delete");
    } else if (s.selected) {
      for (const a of ["reply", "replyAll", "forward", "flag", "moveTo", "delete"] as const) on.add(a);
      on.add(s.selected.unread ? "markRead" : "markUnread");
    }
  }
  return MENU_ACTIONS.filter((a) => on.has(a));
}
