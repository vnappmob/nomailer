// Unit tests for card ux-42, slice 7 (D88): Expand all and Collapse all,
// hiding an account from the folder pane, and Go to folder across accounts.
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { canHideAccount, hiddenAccounts, isCollapsed, sectionShown, setAllCollapsed, wouldChange } from "../src/lib/accounts.ts";
import { paneAccounts } from "../src/lib/railFilter.ts";
import { flatMatches, folderMatches, matchCountText } from "../src/lib/moveTargets.ts";

const own = (id, inPane = true) => ({ id, parentId: null, inPane });
const linked = (id, parentId) => ({ id, parentId });

test("Expand all and Collapse all set every given section and leave others alone", () => {
  const accounts = [own(1), linked(3, 1), own(2)];
  const start = { 9: true };
  const collapsed = setAllCollapsed(start, accounts, true);
  assert.deepEqual(collapsed, { 1: true, 2: true, 3: true, 9: true });
  assert.deepEqual(setAllCollapsed(collapsed, accounts, false), { 1: false, 2: false, 3: false, 9: true });
});

test("a menu item is dimmed when it would change nothing, linked accounts counting", () => {
  const accounts = [own(1), linked(3, 1), own(2)];
  // Defaults: own accounts expanded, the linked one collapsed.
  assert.equal(wouldChange({}, accounts, false), true);
  assert.equal(wouldChange({}, accounts, true), true);
  const all = setAllCollapsed({}, accounts, true);
  assert.equal(wouldChange(all, accounts, true), false);
  assert.equal(wouldChange(all, accounts, false), true);
  assert.equal(isCollapsed(setAllCollapsed({}, accounts, false), accounts[1]), false);
  assert.equal(wouldChange(setAllCollapsed({}, accounts, false), accounts, false), false);
});

test("a hidden account leaves the folder pane with the accounts reached through it", () => {
  const accounts = [own(1), linked(3, 1), own(2, false), own(4)];
  assert.deepEqual(paneAccounts(accounts, null).map((a) => a.id), [1, 3, 4]);
  assert.deepEqual(hiddenAccounts(accounts).map((a) => a.id), [2]);
  assert.equal(sectionShown(accounts, accounts[2]), false);
  const parentHidden = [own(1, false), linked(3, 1), own(2)];
  assert.deepEqual(paneAccounts(parentHidden, null).map((a) => a.id), [2]);
  assert.equal(sectionShown(parentHidden, parentHidden[1]), false);
});

test("filtering on a hidden account shows it, and the accounts under it", () => {
  const accounts = [own(1, false), linked(3, 1), own(2)];
  assert.deepEqual(paneAccounts(accounts, 1).map((a) => a.id), [1, 3]);
  assert.deepEqual(paneAccounts(accounts, 2).map((a) => a.id), [2]);
});

test("Hide is offered only while another own account stays in the pane", () => {
  assert.equal(canHideAccount([own(1)], 1), false);
  assert.equal(canHideAccount([own(1), own(2)], 1), true);
  assert.equal(canHideAccount([own(1), own(2, false)], 1), false);
  assert.equal(canHideAccount([own(1), own(2, false)], 2), false);
  assert.equal(canHideAccount([own(1), linked(3, 1), own(2)], 3), false);
  assert.equal(canHideAccount([own(1), own(2), own(4)], 4), true);
});

const box = (id, name, parentId = null, serverName) => ({ id, name, parentId, role: null, ...(serverName ? { serverName } : {}) });

test("Go to folder matches by the shown name and by the server's, across accounts", () => {
  const groups = [
    { account: 2, mailboxes: [box(24, "Receipts"), box(25, "Home"), box(26, "Recipes", 25)] },
    { account: 1, mailboxes: [box(6, "Projects"), box(9, "Supplier records", 6), box(8, "Deleted Items", null, "Trash")] },
    { account: 4, mailboxes: [box(43, "Receipts 2026")] },
  ];
  const found = flatMatches(groups, "REC");
  assert.deepEqual(found.map((f) => [f.account, f.mailbox.id, f.parent]), [
    [2, 26, "Home"],
    [2, 24, null],
    [1, 9, "Projects"],
    [4, 43, null],
  ]);
  // The server's own name finds a renamed folder.
  assert.deepEqual(flatMatches(groups, "trash").map((f) => f.mailbox.id), [8]);
  assert.deepEqual(flatMatches(groups, "  "), []);
  assert.equal(folderMatches(box(1, "Résumés"), "resume"), true);
});

test("the footer counts folders and accounts", () => {
  assert.equal(matchCountText(4, 3), "4 folders in 3 accounts");
  assert.equal(matchCountText(1, 1), "1 folder");
  assert.equal(matchCountText(3, 1), "3 folders");
});
