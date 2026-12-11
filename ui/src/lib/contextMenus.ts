/**
 * The context menus, built as groups (card ux-112, Design Reference "ctx-spec").
 * Pure functions: the app passes in what is true now and the actions to run,
 * and gets items back. The order of groups is respond or open, triage,
 * organize, less common, destructive; a menu uses only the groups it has, and
 * separators are put between the groups here, never set per item, so hiding an
 * item never leaves a stray line.
 */

import type { MenuItem } from "./ContextMenu.svelte";
import type { ShortcutAction } from "./shortcuts";

/** One group of rows; `false` entries are left out so a builder can write `cond && item`. */
export type Group = (MenuItem | false | null | undefined)[];

/**
 * The items of the groups in order with a separator before the first row of
 * every group after the first; empty groups vanish with their separator.
 * Whatever `separator` the rows carry is replaced.
 */
export function grouped(...groups: Group[]): MenuItem[] {
  const out: MenuItem[] = [];
  for (const group of groups) {
    const rows = group.filter((r): r is MenuItem => !!r);
    rows.forEach((row, i) => {
      const { separator: _, ...rest } = row;
      out.push(i === 0 && out.length > 0 ? { ...rest, separator: true } : rest);
    });
  }
  return out;
}

/** The heading row of a menu that acts on several things ("4 messages"). */
export const heading = (label: string): MenuItem => ({ label, heading: true, onselect: () => {} });

const noop = () => {};

// ---- a message ----------------------------------------------------------------

export interface MessageMenu {
  unread: boolean;
  flagged: boolean;
  pinned: boolean;
  muted: boolean;
  /** The message is snoozed, or the open folder is Snoozed: Unsnooze is offered. */
  snoozed: boolean;
  /** A folder shared to read only: nothing can be snoozed out of it. */
  readOnly: boolean;
  canArchive: boolean;
  /** The account has a Junk folder; `inJunk` turns Junk into Not junk. */
  hasJunk: boolean;
  inJunk: boolean;
  /** Block sender: the server keeps rules and the message has a sender. */
  canBlock: boolean;
  canRule: boolean;
  /** The key shown for an action ("" for none). */
  hint: (action: ShortcutAction) => string;
  flagHint: string;
  sub: { followUp: MenuItem[]; move: MenuItem[]; categorize: MenuItem[]; snooze: MenuItem[] };
  run: {
    reply: () => void;
    replyAll: () => void;
    forward: () => void;
    forwardAttachment: () => void;
    read: () => void;
    flag: () => void;
    pin: () => void;
    mute: () => void;
    unsnooze: () => void;
    archive: () => void;
    newWindow: () => void;
    saveEml: () => void;
    rule: () => void;
    junk: () => void;
    block: () => void;
    remove: () => void;
  };
}

const withHint = (hint: string): { hint?: string } => (hint ? { hint } : {});

/** The menu of one message: respond, triage, organize, More ›, then Junk › and Delete. */
export function messageMenu(c: MessageMenu): MenuItem[] {
  const more = grouped(
    [
      { label: "Forward as attachment", onselect: c.run.forwardAttachment },
      { label: c.muted ? "Unmute conversation" : "Mute conversation", onselect: c.run.mute },
    ],
    [
      { label: "Open in new window", onselect: c.run.newWindow },
      { label: "Save as .eml…", onselect: c.run.saveEml },
    ],
    [c.canRule && { label: "Create rule…", onselect: c.run.rule }],
  );
  const junk = grouped([
    { label: c.inJunk ? "Not junk" : "Mark as junk", onselect: c.run.junk },
    c.canBlock && { label: "Block sender", onselect: c.run.block },
  ]);
  return grouped(
    [
      { label: "Reply", icon: "reply", ...withHint(c.hint("reply")), onselect: c.run.reply },
      { label: "Reply all", icon: "replyAll", ...withHint(c.hint("replyAll")), onselect: c.run.replyAll },
      { label: "Forward", icon: "forward", ...withHint(c.hint("forward")), onselect: c.run.forward },
    ],
    [
      {
        label: c.unread ? "Mark as read" : "Mark as unread",
        icon: c.unread ? "read" : "unread",
        ...withHint(c.hint(c.unread ? "markRead" : "markUnread")),
        onselect: c.run.read,
      },
      { label: c.flagged ? "Clear flag" : "Flag", icon: "flag", ...withHint(c.flagHint), onselect: c.run.flag },
      { label: "Follow up", submenu: c.sub.followUp, onselect: noop },
      { label: c.pinned ? "Unpin" : "Pin", icon: "pin", onselect: c.run.pin },
    ],
    [
      { label: "Move to", icon: "move", ...withHint(c.hint("moveTo")), submenu: c.sub.move, onselect: noop },
      c.canArchive && !c.readOnly && { label: "Archive", icon: "archive", onselect: c.run.archive },
      { label: "Categorize", icon: "tag", submenu: c.sub.categorize, onselect: noop },
      !c.readOnly && { label: "Snooze", icon: "clock", submenu: c.sub.snooze, onselect: noop },
      c.snoozed && { label: "Unsnooze", onselect: c.run.unsnooze },
    ],
    [{ label: "More", icon: "more", submenu: more, onselect: noop }],
    [
      c.hasJunk && { label: "Junk", icon: "warning", submenu: junk, onselect: noop },
      { label: "Delete", icon: "trash", ...withHint(c.hint("delete")), danger: true, onselect: c.run.remove },
    ],
  );
}

// ---- several messages -----------------------------------------------------------

export interface BulkMenu {
  count: number;
  anyUnread: boolean;
  allFlagged: boolean;
  allPinned: boolean;
  allMuted: boolean;
  anySnoozed: boolean;
  readOnly: boolean;
  canArchive: boolean;
  /** The messages belong to one account: Move to can be offered (D50). */
  oneAccount: boolean;
  canDelete: boolean;
  hint: (action: ShortcutAction) => string;
  flagHint: string;
  sub: { followUp: MenuItem[]; move: MenuItem[]; categorize: MenuItem[]; snooze: MenuItem[] };
  run: {
    read: () => void;
    flag: () => void;
    pin: () => void;
    mute: () => void;
    unsnooze: () => void;
    archive: () => void;
    remove: () => void;
  };
}

/** The menu of a multiple selection: "N messages", triage, organize, Mute, Delete. */
export function bulkMenu(c: BulkMenu): MenuItem[] {
  const body = grouped(
    [
      { label: c.anyUnread ? "Mark as read" : "Mark as unread", icon: c.anyUnread ? "read" : "unread", ...withHint(c.hint(c.anyUnread ? "markRead" : "markUnread")), onselect: c.run.read },
      { label: c.allFlagged ? "Clear flag" : "Flag", icon: "flag", ...withHint(c.flagHint), onselect: c.run.flag },
      { label: "Follow up", submenu: c.sub.followUp, onselect: noop },
      { label: c.allPinned ? "Unpin" : "Pin", icon: "pin", onselect: c.run.pin },
    ],
    [
      c.oneAccount && { label: "Move to", icon: "move", ...withHint(c.hint("moveTo")), submenu: c.sub.move, onselect: noop },
      c.canArchive && !c.readOnly && { label: "Archive", icon: "archive", onselect: c.run.archive },
      { label: "Categorize", icon: "tag", submenu: c.sub.categorize, onselect: noop },
      !c.readOnly && { label: "Snooze", icon: "clock", submenu: c.sub.snooze, onselect: noop },
      c.anySnoozed && { label: "Unsnooze", onselect: c.run.unsnooze },
    ],
    [{ label: c.allMuted ? "Unmute conversations" : "Mute conversations", icon: "bellOff", onselect: c.run.mute }],
    [c.canDelete && { label: "Delete", icon: "trash", ...withHint(c.hint("delete")), danger: true, onselect: c.run.remove }],
  );
  return [heading(`${c.count} messages`), ...body];
}

// ---- a folder ---------------------------------------------------------------------

export interface FolderMenu {
  pinned: boolean;
  canNew: boolean;
  canEdit: boolean;
  canShare: boolean;
  shareLabel: string;
  canCopy: boolean;
  canEmpty: boolean;
  canUpload: boolean;
  /** The keys of folders that are on this account's server or computer (F2, Delete). */
  keys: boolean;
  newHint: string;
  deleteHint?: string;
  /** Expand all subfolders and Collapse all subfolders (card ux-124): null for a folder without subfolders; each is dimmed when it would change nothing (D88). */
  subtree: { expand: boolean; collapse: boolean } | null;
  run: {
    markRead: () => void;
    favourite: () => void;
    expandAll: () => void;
    collapseAll: () => void;
    newFolder: () => void;
    rename: () => void;
    move: () => void;
    share: () => void;
    copy: () => void;
    exportMbox: () => void;
    upload: () => void;
    empty: () => void;
    remove: () => void;
  };
}

/** The menu of a folder: daily use, its subtree, create and change, share and take out, then Empty and Delete. */
export function folderMenu(c: FolderMenu): MenuItem[] {
  return grouped(
    [
      { label: "Mark all as read", icon: "unread", onselect: c.run.markRead },
      { label: c.pinned ? "Remove from Favourites" : "Add to Favourites", icon: "star", onselect: c.run.favourite },
    ],
    [
      c.subtree && { label: "Expand all subfolders", icon: "expandAll", disabled: !c.subtree.expand, onselect: c.run.expandAll },
      c.subtree && { label: "Collapse all subfolders", icon: "collapseAll", disabled: !c.subtree.collapse, onselect: c.run.collapseAll },
    ],
    [
      c.canNew && { label: "New subfolder…", icon: "plus", ...withHint(c.newHint), onselect: c.run.newFolder },
      c.canEdit && { label: "Rename folder…", icon: "edit", ...(c.keys ? { hint: "F2" } : {}), onselect: c.run.rename },
      c.canEdit && { label: "Move folder…", icon: "move", onselect: c.run.move },
    ],
    [
      c.canShare && { label: c.shareLabel, icon: "contacts", onselect: c.run.share },
      c.canCopy && { label: "Copy to account…", icon: "copy", onselect: c.run.copy },
      { label: "Export as .mbox…", icon: "import", onselect: c.run.exportMbox },
      c.canUpload && { label: "Upload to server…", icon: "import", onselect: c.run.upload },
    ],
    [
      c.canEmpty && { label: "Empty folder…", icon: "ban", danger: true, onselect: c.run.empty },
      c.canEdit && { label: "Delete folder…", icon: "trash", ...withHint(c.deleteHint ?? ""), danger: true, onselect: c.run.remove },
    ],
  );
}

// ---- an account (folder pane header and rail icon) -------------------------------------

export interface AccountMenu {
  /** The account's name as the folder items show it (card ux-124). */
  name: string;
  /** Expand and Collapse all folders of this account (card ux-124): listed when its section is in the pane; each is dimmed when it would change nothing (D88). */
  folders: { expand: boolean; collapse: boolean } | null;
  /** Collapse all / Expand all, listed only when the account's section is shown unfiltered. */
  expandCollapse: MenuItem[];
  markReadDisabled: boolean;
  canNewFolder: boolean;
  newHint: string;
  /** "Show in folder pane", "Hide from folder pane" or none. */
  pane: MenuItem | null;
  quota: { checked: boolean; disabled: boolean; onselect: () => void };
  colours: MenuItem[] | null;
  /** Move up and Move down, or null when the account cannot be placed. */
  place: { first: boolean; last: boolean; up: () => void; down: () => void } | null;
  run: {
    markRead: () => void;
    newFolder: () => void;
    expandFolders: () => void;
    collapseFolders: () => void;
    collapseOthers: () => void;
    settings: () => void;
  };
}

/** Longest account name the folder items show whole; a longer one ends in "…" (card ux-124). */
const MENU_NAME_MAX = 24;

/** `name` cut to {@link MENU_NAME_MAX} characters with "…", for a menu item that names the account. */
export function menuName(name: string): string {
  const chars = [...name];
  return chars.length <= MENU_NAME_MAX ? name : `${chars.slice(0, MENU_NAME_MAX - 1).join("").trimEnd()}…`;
}

/** The menu of an account: work, its folders, every account, display, arrangement, then the settings. */
export function accountMenu(c: AccountMenu): MenuItem[] {
  const name = menuName(c.name);
  return grouped(
    [
      { label: "Mark all as read", icon: "unread", disabled: c.markReadDisabled, onselect: c.run.markRead },
      c.canNewFolder && { label: "New folder…", icon: "plus", ...withHint(c.newHint), onselect: c.run.newFolder },
    ],
    [
      c.folders && { label: `Expand all folders in ${name}`, icon: "expandAll", disabled: !c.folders.expand, onselect: c.run.expandFolders },
      c.folders && { label: `Collapse all folders in ${name}`, icon: "collapseAll", disabled: !c.folders.collapse, onselect: c.run.collapseFolders },
    ],
    [
      { label: "Collapse other accounts", onselect: c.run.collapseOthers },
      ...c.expandCollapse,
    ],
    [
      c.pane && { ...c.pane, icon: c.pane.label.startsWith("Hide") ? "eye" : undefined },
      {
        label: "Show mailbox space in the folder pane",
        checked: c.quota.checked,
        disabled: c.quota.disabled,
        onselect: c.quota.onselect,
      },
    ],
    [
      c.colours && { label: "Colour", icon: "palette", submenu: c.colours, onselect: noop },
      c.place && { label: "Move up", disabled: c.place.first, onselect: c.place.up },
      c.place && { label: "Move down", disabled: c.place.last, onselect: c.place.down },
    ],
    [{ label: "Account settings…", icon: "settings", onselect: c.run.settings }],
  );
}

// ---- a calendar event ----------------------------------------------------------------------

export interface EventMenu {
  /** The user is an attendee who can answer; `answer` is the answer given so far. */
  canAnswer: boolean;
  answer: "accepted" | "tentative" | "declined" | null;
  /** Read only (a subscription, a calendar shared for viewing): the answer and edit groups are dimmed. */
  readOnly: boolean;
  /** The event has attendees besides the user: Email attendees is offered. */
  hasAttendees: boolean;
  private: boolean;
  /** Only the organizer sets Private. */
  canSetPrivate: boolean;
  /** The user organizes the meeting: Delete is "Cancel meeting…". */
  organizer: boolean;
  showAs: MenuItem[];
  categorize: MenuItem[];
  run: {
    open: () => void;
    accept: () => void;
    tentative: () => void;
    decline: () => void;
    /** Absent where an event cannot propose a new time (only an invitation in mail can). */
    propose?: () => void;
    togglePrivate: () => void;
    email: () => void;
    remove: () => void;
  };
}

/** The menu of an event: open, answer, show as and categorize, email, then Delete. */
export function eventMenu(c: EventMenu): MenuItem[] {
  const off = c.readOnly;
  return grouped(
    [{ label: "Open", icon: "external", hint: "↩", onselect: c.run.open }],
    [
      c.canAnswer && { label: "Accept", icon: "check", checked: c.answer === "accepted", disabled: off, onselect: c.run.accept },
      c.canAnswer && { label: "Tentative", checked: c.answer === "tentative", disabled: off, onselect: c.run.tentative },
      c.canAnswer && { label: "Decline", checked: c.answer === "declined", disabled: off, onselect: c.run.decline },
      c.canAnswer && c.run.propose && { label: "Propose new time…", icon: "clock", disabled: off, onselect: c.run.propose },
    ],
    [
      { label: "Show as", submenu: c.showAs, disabled: off, onselect: noop },
      { label: "Categorize", icon: "tag", submenu: c.categorize, disabled: off, onselect: noop },
      { label: "Private", icon: "lock", checked: c.private, disabled: off || !c.canSetPrivate, onselect: c.run.togglePrivate },
    ],
    [c.hasAttendees && { label: "Email attendees", icon: "mail", onselect: c.run.email }],
    [
      !off && {
        label: c.organizer && c.hasAttendees ? "Cancel meeting…" : "Delete",
        icon: "trash",
        hint: "⌫",
        danger: true,
        onselect: c.run.remove,
      },
    ],
  );
}

// ---- a contact ---------------------------------------------------------------------------------

export interface ContactMenu {
  /** A card of a read-only book or the Directory: only the first group and Add to contacts remain. */
  readOnly: boolean;
  isGroup: boolean;
  hasEmail: boolean;
  /** Add to contacts, for a Directory entry. */
  canAdd: boolean;
  /** Groups of the book to add to, or empty. */
  groups: MenuItem[];
  /** `meeting` is absent where a contact cannot start an event (the app has no such path yet). */
  run: { message: () => void; meeting?: () => void; edit: () => void; exportCard: () => void; add: () => void; remove: () => void };
}

/** The menu of a contact row: reach them, change the card, then Delete. */
export function contactMenu(c: ContactMenu): MenuItem[] {
  const reach: Group = [
    { label: "New message", icon: "mail", disabled: !c.hasEmail, onselect: c.run.message },
    !c.isGroup && c.run.meeting && { label: "New meeting", icon: "calendar", disabled: !c.hasEmail, onselect: c.run.meeting },
  ];
  if (c.readOnly) return grouped(reach, [c.canAdd && { label: "Add to contacts", icon: "plus", onselect: c.run.add }]);
  return grouped(
    reach,
    [
      { label: "Edit", icon: "edit", onselect: c.run.edit },
      !c.isGroup && {
        label: "Add to group",
        icon: "contacts",
        submenu: c.groups.length > 0 ? c.groups : [{ label: "No groups yet", disabled: true, onselect: noop }],
        onselect: noop,
      },
      !c.isGroup && { label: "Export card…", icon: "import", onselect: c.run.exportCard },
    ],
    [{ label: "Delete", icon: "trash", hint: "⌫", danger: true, onselect: c.run.remove }],
  );
}
