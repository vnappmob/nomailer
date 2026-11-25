// Unit tests for several accounts in one window, slice 1 (card ux-38, D50):
// account order, colours, rail icons and the Mail badge. Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  accountColour,
  accountColourStyle,
  accountInitials,
  accountTitle,
  allInboxesUnread,
  badgeText,
  collapseOthers,
  groupByOffer,
  inboxUnreadOf,
  isCollapsed,
  loadSections,
  mergeByAccount,
  movedText,
  moveAccount,
  saveSections,
  setCollapsed,
  ownAccounts,
  reordered,
  withoutText,
} from "../src/lib/accounts.ts";

const work = { id: 1, name: "Work", username: "minh@example.test", parentId: null };
const personal = { id: 2, name: "Personal", username: "minh@home.example.test", parentId: null };
const team = { id: 3, name: "Team Mailbox", username: "minh@example.test", parentId: 1 };
const shop = { id: 4, name: "Harbor Shop", username: "shop@example.test" };

test("linked accounts get no rail icon and are not own accounts", () => {
  assert.deepEqual(
    ownAccounts([work, team, personal, shop]).map((a) => a.id),
    [1, 2, 4],
  );
});

test("colours follow the order accounts were added, and none with one account", () => {
  assert.equal(accountColour([work], 1), null);
  assert.equal(accountColour([personal, work], 1), 1);
  assert.equal(accountColour([personal, work], 2), 2);
  assert.equal(accountColour([work, personal, team], 3), 3);
  assert.equal(accountColour([work, personal], 99), null);
  const nine = Array.from({ length: 9 }, (_, i) => ({ id: i + 1, parentId: null }));
  assert.equal(accountColour(nine, 9), 1);
  assert.equal(accountColourStyle([work, personal], 2), "--acct: var(--cal-2);");
  assert.equal(accountColourStyle([work], 1), "");
});

test("a stored colour wins; accounts without one keep the derived colour", () => {
  const chosen = { ...personal, colour: 6 };
  assert.equal(accountColour([work, chosen], 2), 6);
  assert.equal(accountColour([work, chosen], 1), 1);
  assert.equal(accountColourStyle([work, chosen], 2), "--acct: var(--cal-6);");
  // Out of range or null falls back to the derived colour.
  assert.equal(accountColour([work, { ...personal, colour: 12 }], 2), 2);
  assert.equal(accountColour([work, { ...personal, colour: null }], 2), 2);
  // One account shows no colour, stored or not.
  assert.equal(accountColour([{ ...work, colour: 4 }], 1), null);
});

test("initials: one letter for one word, two otherwise, an address uses its local part", () => {
  assert.equal(accountInitials(work), "W");
  assert.equal(accountInitials(shop), "HS");
  assert.equal(accountInitials({ name: "Minh van Tran", username: "x@example.test" }), "MT");
  assert.equal(accountInitials({ name: "pilot@example.test", username: "pilot@example.test" }), "P");
  assert.equal(accountInitials({ name: "first.last@example.test", username: "first.last@example.test" }), "FL");
  assert.equal(accountInitials({ name: "  ", username: "zed@example.test" }), "Z");
  assert.equal(accountInitials({ name: "élan vital", username: "e@example.test" }), "ÉV");
});

test("the tooltip names the account and its address", () => {
  assert.equal(accountTitle(work), "Work · minh@example.test");
  assert.equal(accountTitle({ name: "a@example.test", username: "a@example.test" }), "a@example.test");
});

test("the Mail badge adds the Inbox counts of own accounts only", () => {
  assert.equal(allInboxesUnread([work, personal, team], { 1: 5, 2: 4, 3: 7 }), 9);
  assert.equal(allInboxesUnread([work], {}), 0);
  assert.equal(badgeText(7), "7");
  assert.equal(badgeText(99), "99");
  assert.equal(badgeText(100), "99+");
});

test("groups: own accounts in order with their linked accounts, those without offers apart", () => {
  const g = groupByOffer([work, personal, team, shop], (a) => a.id !== 4);
  assert.deepEqual(
    g.shown.map((a) => a.id),
    [1, 3, 2],
  );
  assert.deepEqual(
    g.without.map((a) => a.id),
    [4],
  );
});

test("the line naming accounts without calendars", () => {
  assert.equal(withoutText([], "calendars"), null);
  assert.equal(withoutText(["Harbor Shop"], "calendars"), "Harbor Shop has no calendars on its server.");
  assert.equal(withoutText(["Personal", "Harbor Shop"], "calendars"), "Personal and Harbor Shop have no calendars on their server.");
  assert.equal(withoutText(["A", "B", "C"], "address books"), "A, B and C have no address books on their server.");
});

test("dropping an icon before another, or at the end, reorders the ids", () => {
  assert.deepEqual(reordered([1, 2, 4], 4, 1), [4, 1, 2]);
  assert.deepEqual(reordered([1, 2, 4], 1, null), [2, 4, 1]);
  assert.deepEqual(reordered([1, 2, 4], 2, 2), [1, 2, 4]);
  assert.deepEqual(reordered([1, 2, 4], 1, 4), [2, 1, 4]);
  assert.deepEqual(reordered([1, 2, 4], 1, 99), [1, 2, 4]);
});

// ---- Slice 2: every account in the folder pane ----

const memory = (initial = {}) => {
  const data = { ...initial };
  return { data, storage: () => ({ getItem: (k) => data[k] ?? null, setItem: (k, v) => (data[k] = v) }) };
};

test("own accounts start expanded and linked accounts collapsed", () => {
  assert.equal(isCollapsed({}, work), false);
  assert.equal(isCollapsed({}, shop), false);
  assert.equal(isCollapsed({}, team), true);
  assert.equal(isCollapsed({ 1: true, 3: false }, work), true);
  assert.equal(isCollapsed({ 1: true, 3: false }, team), false);
});

test("the collapsed sections are remembered on the device, and bad data is ignored", () => {
  const m = memory();
  assert.deepEqual(loadSections(m.storage), {});
  const s = setCollapsed(setCollapsed({}, 2, true), 3, false);
  saveSections(m.storage, s);
  assert.deepEqual(loadSections(m.storage), { 2: true, 3: false });
  assert.deepEqual(loadSections(memory({ "nomailer.accountSections": "not json" }).storage), {});
  assert.deepEqual(loadSections(memory({ "nomailer.accountSections": "[1,2]" }).storage), {});
  assert.deepEqual(loadSections(memory({ "nomailer.accountSections": '{"1":true,"x":true,"2":"yes"}' }).storage), { 1: true });
  const failing = () => ({ getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); } });
  assert.deepEqual(loadSections(failing), {});
  saveSections(failing, { 1: true });
});

test("Collapse other accounts keeps the account and its linked accounts as they are", () => {
  const all = [work, team, personal, shop];
  assert.deepEqual(collapseOthers({ 3: false, 1: true }, all, 1), { 1: false, 2: true, 3: false, 4: true });
  assert.deepEqual(collapseOthers({}, all, 2), { 1: true, 2: false, 3: true, 4: true });
});

test("the Outbox and refused changes of every account make one list, tagged with the account", () => {
  const merged = mergeByAccount([
    [1, [{ draftId: 10 }]],
    [2, []],
    [4, [{ draftId: 40 }, { draftId: 41 }]],
  ]);
  assert.deepEqual(merged, [
    { draftId: 10, accountId: 1 },
    { draftId: 40, accountId: 4 },
    { draftId: 41, accountId: 4 },
  ]);
});

test("each account's Inbox unread count comes from its stored folders", () => {
  assert.deepEqual(
    inboxUnreadOf({
      1: [{ role: "inbox", unread: 5 }, { role: null, unread: 2 }],
      2: [{ role: "sent", unread: 0 }],
      3: [{ role: "inbox", unread: null }],
    }),
    { 1: 5, 2: 0, 3: 0 },
  );
});

test("moveAccount moves one place among the own accounts and stays put at either end", () => {
  assert.deepEqual(moveAccount([1, 2, 4], 2, -1), [2, 1, 4]);
  assert.deepEqual(moveAccount([1, 2, 4], 2, 1), [1, 4, 2]);
  assert.deepEqual(moveAccount([1, 2, 4], 1, -1), [1, 2, 4]);
  assert.deepEqual(moveAccount([1, 2, 4], 4, 1), [1, 2, 4]);
  // An id that is not an own account (a linked one) changes nothing.
  assert.deepEqual(moveAccount([1, 2, 4], 3, 1), [1, 2, 4]);
});

test("movedText names the account and its new place, counted from one", () => {
  assert.equal(movedText("Work", 1, 3), "Work moved to position 2 of 3.");
  assert.equal(movedText("Harbor Shop", 0, 2), "Harbor Shop moved to position 1 of 2.");
});
