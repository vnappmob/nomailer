// Unit tests for the grouped context menus (card ux-112): which groups each
// builder makes, their order, where separators fall and the bulk heading.
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { accountMenu, bulkMenu, contactMenu, eventMenu, folderMenu, grouped, menuName, messageMenu } from "../src/lib/contextMenus.ts";

const noop = () => {};
const sub = (...labels) => labels.map((label) => ({ label, onselect: noop }));
const hint = () => "";

/** The labels of a menu with "|" where a separator falls. */
const shape = (items) => items.flatMap((i) => (i.separator ? ["|", i.label] : [i.label])).join(", ");

/** The rules of the design: no separator first, none twice in a row (one per item), none last. */
function wellFormed(items) {
  assert.ok(items.length > 0);
  assert.notEqual(items[0].separator, true, "no separator before the first row");
  assert.notEqual(items.at(-1).heading, true);
}

const message = (over = {}) => ({
  unread: true,
  flagged: false,
  pinned: false,
  muted: false,
  snoozed: false,
  readOnly: false,
  canArchive: true,
  hasJunk: true,
  inJunk: false,
  canBlock: true,
  canRule: true,
  hint,
  flagHint: "",
  sub: { followUp: sub("Today"), move: sub("Inbox"), categorize: sub("Work"), snooze: sub("Later") },
  run: new Proxy({}, { get: () => noop }),
  ...over,
});

test("grouped puts one separator between non-empty groups and none at the ends", () => {
  const a = { label: "a", onselect: noop };
  const b = { label: "b", separator: true, onselect: noop };
  const c = { label: "c", onselect: noop };
  assert.equal(shape(grouped([a], [], [b, c], [false, null])), "a, |, b, c");
  assert.equal(shape(grouped([], [a])), "a");
  assert.equal(shape(grouped([false], [a], [c])), "a, |, c");
  assert.deepEqual(grouped(), []);
});

test("a message menu has five groups in the order respond, triage, organize, more, destructive", () => {
  const items = messageMenu(message());
  assert.equal(
    shape(items),
    "Reply, Reply all, Forward, |, Mark as read, Flag, Follow up, Pin, |, Move to, Archive, Categorize, Snooze, |, More, |, Junk, Delete",
  );
  wellFormed(items);
  assert.equal(items.filter((i) => i.submenu).length, 6);
});

test("the choice lists of a message are submenus and carry no icon", () => {
  const items = messageMenu(message());
  const by = (l) => items.find((i) => i.label === l);
  assert.deepEqual(by("Follow up").submenu.map((i) => i.label), ["Today"]);
  assert.deepEqual(by("Move to").submenu.map((i) => i.label), ["Inbox"]);
  assert.deepEqual(by("Categorize").submenu.map((i) => i.label), ["Work"]);
  assert.deepEqual(by("Snooze").submenu.map((i) => i.label), ["Later"]);
  for (const i of items) for (const child of i.submenu ?? []) assert.equal(child.icon, undefined);
});

test("More holds the rare commands in three groups, Create rule only with rules", () => {
  const more = (o) => messageMenu(message(o)).find((i) => i.label === "More").submenu;
  assert.equal(
    shape(more({})),
    "Forward as attachment, Mute conversation, |, Open in new window, Save as .eml…, |, Create rule…",
  );
  assert.equal(shape(more({ canRule: false })), "Forward as attachment, Mute conversation, |, Open in new window, Save as .eml…");
  assert.equal(more({ muted: true })[1].label, "Unmute conversation");
});

test("Junk is a submenu of Junk or Not junk and Block sender, in the default colour", () => {
  const junk = (o) => messageMenu(message(o)).find((i) => i.label === "Junk");
  assert.equal(shape(junk({}).submenu), "Mark as junk, Block sender");
  assert.equal(shape(junk({ canBlock: false }).submenu), "Mark as junk");
  assert.equal(shape(junk({ inJunk: true }).submenu), "Not junk, Block sender");
  assert.ok(junk({}).submenu.every((i) => !i.danger));
  assert.equal(messageMenu(message({ hasJunk: false })).some((i) => i.label === "Junk"), false);
});

test("Delete is last and the only danger row of a message menu", () => {
  const items = messageMenu(message());
  assert.equal(items.at(-1).label, "Delete");
  assert.deepEqual(items.filter((i) => i.danger).map((i) => i.label), ["Delete"]);
});

test("labels follow the state: read, flag, pin, snooze", () => {
  const labels = (o) => messageMenu(message(o)).map((i) => i.label);
  const l = labels({ unread: false, flagged: true, pinned: true, snoozed: true });
  for (const x of ["Mark as unread", "Clear flag", "Unpin", "Unsnooze"]) assert.ok(l.includes(x), x);
  const ro = labels({ readOnly: true });
  assert.equal(ro.includes("Snooze"), false);
  assert.equal(ro.includes("Archive"), false);
  assert.equal(labels({ canArchive: false }).includes("Archive"), false);
});

test("hiding every item of a group removes its separator too", () => {
  const items = messageMenu(message({ hasJunk: false }));
  assert.equal(shape(items.slice(-2)), "|, More, |, Delete");
  wellFormed(items);
});

test("a bulk menu starts with a heading that is not selectable and leaves the Reply group out", () => {
  const bulk = (o = {}) => ({
    count: 4,
    anyUnread: true,
    allFlagged: false,
    allPinned: false,
    allMuted: false,
    anySnoozed: false,
    readOnly: false,
    canArchive: true,
    oneAccount: true,
    canDelete: true,
    hint,
    flagHint: "",
    sub: { followUp: sub("Today"), move: sub("Inbox"), categorize: sub("Work"), snooze: sub("Later") },
    run: new Proxy({}, { get: () => noop }),
    ...o,
  });
  const items = bulkMenu(bulk());
  assert.equal(items[0].label, "4 messages");
  assert.equal(items[0].heading, true);
  assert.equal(items[0].separator, undefined);
  assert.equal(items[1].separator, undefined, "no separator right after the heading");
  assert.equal(
    shape(items.slice(1)),
    "Mark as read, Flag, Follow up, Pin, |, Move to, Archive, Categorize, Snooze, |, Mute conversations, |, Delete",
  );
  assert.equal(bulkMenu(bulk({ count: 12 }))[0].label, "12 messages");
  assert.equal(shape(bulkMenu(bulk({ oneAccount: false })).slice(1)).includes("Move to"), false);
  assert.equal(bulkMenu(bulk({ canDelete: false })).at(-1).label, "Mute conversations");
  assert.ok(bulkMenu(bulk({ allMuted: true })).some((i) => i.label === "Unmute conversations"));
});

const folder = (o = {}) => ({
  pinned: false,
  canNew: true,
  canEdit: true,
  canShare: true,
  shareLabel: "Share folder…",
  canCopy: true,
  canEmpty: false,
  canUpload: false,
  keys: true,
  newHint: "⇧⌘N",
  subtree: null,
  run: new Proxy({}, { get: () => noop }),
  ...o,
});

test("a folder menu has four groups; Empty and Delete are last and danger", () => {
  const items = folderMenu(folder({ canEmpty: true }));
  assert.equal(
    shape(items),
    "Mark all as read, Add to Favourites, |, New subfolder…, Rename folder…, Move folder…, |, Share folder…, Copy to account…, Export as .mbox…, |, Empty folder…, Delete folder…",
  );
  assert.deepEqual(items.filter((i) => i.danger).map((i) => i.label), ["Empty folder…", "Delete folder…"]);
  assert.equal(folderMenu(folder({ pinned: true }))[1].label, "Remove from Favourites");
});

test("a folder with subfolders offers Expand and Collapse all subfolders after its daily group, dimmed when they change nothing (ux-124)", () => {
  const items = folderMenu(folder({ subtree: { expand: false, collapse: true } }));
  assert.ok(shape(items).startsWith("Mark all as read, Add to Favourites, |, Expand all subfolders, Collapse all subfolders, |, New subfolder…"));
  assert.equal(items.find((i) => i.label === "Expand all subfolders").disabled, true);
  assert.equal(items.find((i) => i.label === "Collapse all subfolders").disabled, false);
  assert.equal(folderMenu(folder()).some((i) => i.label.includes("subfolders")), false);
  wellFormed(items);
});

test("a system folder has no Rename, Move or Delete and its group shrinks", () => {
  const items = folderMenu(folder({ canEdit: false, canShare: false, canCopy: false }));
  assert.equal(shape(items), "Mark all as read, Add to Favourites, |, New subfolder…, |, Export as .mbox…");
  wellFormed(items);
});

const account = (o = {}) => ({
  name: "Work",
  folders: null,
  expandCollapse: sub("Expand all accounts", "Collapse all accounts"),
  markReadDisabled: false,
  canNewFolder: true,
  newHint: "",
  pane: { label: "Hide from folder pane", onselect: noop },
  quota: { checked: false, disabled: false, onselect: noop },
  colours: sub("Teal", "Indigo"),
  place: { first: true, last: false, up: noop, down: noop },
  run: new Proxy({}, { get: () => noop }),
  ...o,
});

test("an account menu groups work, display, arrangement and settings; colours are one submenu", () => {
  const items = accountMenu(account());
  assert.equal(
    shape(items),
    "Mark all as read, New folder…, |, Collapse other accounts, Expand all accounts, Collapse all accounts, |, Hide from folder pane, Show mailbox space in the folder pane, |, Colour, Move up, Move down, |, Account settings…",
  );
  assert.equal(items.find((i) => i.label === "Colour").submenu.length, 2);
  assert.equal(items.find((i) => i.label === "Move up").disabled, true);
  assert.equal(items.some((i) => i.danger), false);
});

test("an account menu names the account in Expand and Collapse all folders, in their own group (ux-124)", () => {
  const items = accountMenu(account({ folders: { expand: true, collapse: false } }));
  assert.ok(
    shape(items).startsWith(
      "Mark all as read, New folder…, |, Expand all folders in Work, Collapse all folders in Work, |, Collapse other accounts, Expand all accounts, Collapse all accounts, |, Hide from folder pane",
    ),
  );
  assert.equal(items.find((i) => i.label === "Expand all folders in Work").disabled, false);
  assert.equal(items.find((i) => i.label === "Collapse all folders in Work").disabled, true);
  wellFormed(items);
  const long = accountMenu(account({ name: "Customer Service Department Mailbox", folders: { expand: true, collapse: true } }));
  assert.ok(long.some((i) => i.label === `Expand all folders in ${menuName("Customer Service Department Mailbox")}`));
  assert.equal(menuName("Customer Service Department Mailbox"), "Customer Service Depart…");
  assert.equal(menuName("Work"), "Work");
});

test("with one account there is no Colour and no Move rows, and no stray separator", () => {
  const items = accountMenu(account({ colours: null, place: null }));
  assert.equal(items.some((i) => i.label === "Colour" || i.label.startsWith("Move")), false);
  assert.ok(shape(items).endsWith("Collapse all accounts, |, Hide from folder pane, Show mailbox space in the folder pane, |, Account settings…"));
});

const event = (o = {}) => ({
  canAnswer: true,
  answer: "accepted",
  readOnly: false,
  hasAttendees: true,
  private: false,
  canSetPrivate: true,
  organizer: false,
  showAs: sub("Free", "Busy"),
  categorize: sub("Work"),
  run: new Proxy({}, { get: () => noop }),
  ...o,
});

test("an event menu: open, answers, show as, email, then Delete", () => {
  const items = eventMenu(event({ run: { ...Object.fromEntries(["open", "accept", "tentative", "decline", "togglePrivate", "email", "remove"].map((k) => [k, noop])) } }));
  assert.equal(shape(items), "Open, |, Accept, Tentative, Decline, |, Show as, Categorize, Private, |, Email attendees, |, Delete");
  assert.equal(items.find((i) => i.label === "Accept").checked, true);
  assert.equal(items.find((i) => i.label === "Decline").checked, false);
  assert.equal(items.at(-1).danger, true);
  assert.ok(items.find((i) => i.label === "Show as").submenu);
});

test("an event menu leaves out what does not apply and dims what is read only", () => {
  const mine = eventMenu(event({ canAnswer: false, hasAttendees: false }));
  assert.equal(shape(mine), "Open, |, Show as, Categorize, Private, |, Delete");
  const ro = eventMenu(event({ readOnly: true }));
  for (const l of ["Accept", "Tentative", "Decline", "Show as", "Categorize", "Private"]) {
    assert.equal(ro.find((i) => i.label === l).disabled, true, l);
  }
  assert.equal(ro.some((i) => i.label === "Delete"), false);
  assert.equal(eventMenu(event({ canSetPrivate: false })).find((i) => i.label === "Private").disabled, true);
  assert.equal(eventMenu(event({ organizer: true })).at(-1).label, "Cancel meeting…");
});

const NO_MEETING = { message: noop, edit: noop, exportCard: noop, add: noop, remove: noop };
const contact = (o = {}) => ({
  readOnly: false,
  isGroup: false,
  hasEmail: true,
  canAdd: false,
  groups: sub("Friends"),
  run: NO_MEETING,
  ...o,
});

test("a contact menu: reach, change, then Delete; New meeting only when the app can start one", () => {
  assert.equal(shape(contactMenu(contact())), "New message, |, Edit, Add to group, Export card…, |, Delete");
  const withMeeting = contactMenu(contact({ run: { message: noop, meeting: noop, edit: noop, exportCard: noop, add: noop, remove: noop } }));
  assert.equal(shape(withMeeting), "New message, New meeting, |, Edit, Add to group, Export card…, |, Delete");
  assert.equal(contactMenu(contact()).at(-1).danger, true);
});

test("a contact menu: no email dims New message, no groups says so, a group has no Add to group, read only keeps one row", () => {
  assert.equal(contactMenu(contact({ hasEmail: false }))[0].disabled, true);
  const none = contactMenu(contact({ groups: [] })).find((i) => i.label === "Add to group");
  assert.deepEqual(none.submenu.map((i) => [i.label, i.disabled]), [["No groups yet", true]]);
  assert.equal(shape(contactMenu(contact({ isGroup: true }))), "New message, |, Edit, |, Delete");
  assert.equal(shape(contactMenu(contact({ readOnly: true }))), "New message");
});
