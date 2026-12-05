// Unit tests for the unified views of card ux-38, slice 4 (D50): which
// accounts they cover, their counts, and archiving across accounts. Run
// with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  accountsOf,
  archivePlan,
  folderWithRole,
  listNames,
  showsUnified,
  unifiedAccounts,
  unifiedCounts,
  viewLabel,
} from "../src/lib/unified.ts";

const work = { id: 1, parentId: null };
const personal = { id: 2, parentId: null };
const team = { id: 3, parentId: 1 };
const shop = { id: 4 };

test("the views cover the user's own accounts in order, not linked ones", () => {
  assert.deepEqual(unifiedAccounts([work, team, personal, shop]), [1, 2, 4]);
  assert.equal(showsUnified([work, team, personal]), true);
  // One own account and a shared mailbox: no section.
  assert.equal(showsUnified([work, team]), false);
  assert.equal(showsUnified([work]), false);
  assert.equal(viewLabel("inboxes"), "All Inboxes");
});

test("counts add up the included accounts' stored folder counts", () => {
  const folders = {
    1: [
      { id: 1, role: "inbox", unread: 5 },
      { id: 2, role: null, unread: 2 },
      { id: 3, role: "junk", unread: 9 },
      { id: 4, role: "sent", unread: 1 },
      { id: 5, role: "trash", unread: 1 },
      { id: 6, role: "drafts", unread: 1 },
      { id: 7, role: "archive", unread: null },
    ],
    2: [{ id: 21, role: "inbox", unread: 4 }],
    3: [{ id: 31, role: "inbox", unread: 7 }],
  };
  assert.deepEqual(unifiedCounts(folders, [1, 2]), { inboxes: 9, unread: 11 });
  assert.deepEqual(unifiedCounts(folders, []), { inboxes: 0, unread: 0 });
  assert.equal(folderWithRole(folders, 1, "archive"), 7);
  assert.equal(folderWithRole(folders, 2, "archive"), null);
});

test("the accounts of a selection are listed once each", () => {
  assert.deepEqual(accountsOf([{ accountId: 4 }, { accountId: 1 }, { accountId: 4 }, {}]), [4, 1]);
});

test("archive moves each row to its own account's Archive and reports the rest", () => {
  const archives = { 1: 7, 2: null, 4: null };
  const names = { 1: "Work", 2: "Personal", 4: "Harbor Shop" };
  const rows = [
    { id: 10, accountId: 1 },
    { id: 11, accountId: 4 },
    { id: 12, accountId: 1 },
  ];
  const plan = archivePlan(rows, (a) => archives[a] ?? null, (a) => names[a]);
  assert.deepEqual(
    plan.moves.map((m) => [m.row.id, m.to]),
    [
      [10, 7],
      [12, 7],
    ],
  );
  assert.deepEqual(plan.stayed.map((r) => r.id), [11]);
  assert.equal(plan.note, "1 message stayed: Harbor Shop has no Archive folder.");
  const two = archivePlan(
    [{ id: 1, accountId: 2 }, { id: 2, accountId: 4 }],
    (a) => archives[a] ?? null,
    (a) => names[a],
  );
  assert.equal(two.note, "2 messages stayed: Personal and Harbor Shop have no Archive folder.");
  assert.equal(archivePlan([{ id: 1, accountId: 1 }], () => 7, () => "").note, null);
  assert.equal(listNames(["A", "B", "C"]), "A, B and C");
});

test("Unread Mail of one account counts every folder outside Junk, Deleted Items, Sent and Drafts (card ux-28)", () => {
  const f = (id, role, unread) => ({ id, role, unread });
  const folders = {
    1: [f(1, "inbox", 4), f(2, "drafts", 1), f(3, "sent", 2), f(4, "junk", 9), f(5, "trash", 3), f(6, null, 2), f(7, "archive", 1)],
    2: [f(11, "inbox", 50)],
  };
  assert.deepEqual(unifiedCounts(folders, [1]), { inboxes: 4, unread: 7 });
  assert.deepEqual(unifiedCounts(folders, [2]), { inboxes: 50, unread: 50 });
});
