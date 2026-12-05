// Unit tests for the search scope (card ux-42, slice 6, D68); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addResults,
  defaultScope,
  effectiveScope,
  folderFilterShown,
  scopeChoices,
  scopePhrase,
  scopeTargets,
  serverFailedNote,
  targetFilters,
  withAccount,
} from "../src/lib/searchScope.ts";
import { savedSearch } from "../src/lib/housekeeping.ts";

const folder = (over = {}) => ({ view: null, mailboxId: 10, accountId: 1, allOffered: true, ...over });
const inboxes = { 1: 10, 2: 20, 3: null };
const inboxOf = (id) => inboxes[id] ?? null;

test("a folder offers all three scopes and starts on This account", () => {
  assert.deepEqual(scopeChoices(folder()), ["folder", "account", "all"]);
  assert.equal(defaultScope(folder()), "account");
  // One account, the rail filter or the web client: no All accounts.
  assert.deepEqual(scopeChoices(folder({ allOffered: false })), ["folder", "account"]);
  // No folder shown: This account only.
  assert.deepEqual(scopeChoices(folder({ mailboxId: null, allOffered: false })), ["account"]);
});

test("unified views start on All accounts; only All Inboxes has a current folder", () => {
  const view = (name) => folder({ view: name, mailboxId: null });
  assert.deepEqual(scopeChoices(view("inboxes")), ["folder", "all"]);
  assert.deepEqual(scopeChoices(view("unread")), ["all"]);
  assert.deepEqual(scopeChoices(view("flagged")), ["all"]);
  assert.equal(defaultScope(view("flagged")), "all");
});

test("a choice that is no longer offered falls back to the default", () => {
  assert.equal(effectiveScope("all", folder()), "all");
  assert.equal(effectiveScope("all", folder({ allOffered: false })), "account");
  assert.equal(effectiveScope("account", folder({ view: "inboxes", mailboxId: null })), "all");
  assert.equal(effectiveScope(null, folder()), "account");
});

test("targets: the folder, the account with its Folder filter, or every included account", () => {
  const ctx = folder();
  assert.deepEqual(scopeTargets("folder", ctx, [1, 2], inboxOf, 99), [{ accountId: 1, mailboxId: 10 }]);
  assert.deepEqual(scopeTargets("account", ctx, [1, 2], inboxOf, 99), [{ accountId: 1, mailboxId: 99 }]);
  assert.deepEqual(scopeTargets("account", ctx, [1, 2], inboxOf, null), [{ accountId: 1, mailboxId: null }]);
  assert.deepEqual(scopeTargets("all", ctx, [1, 2], inboxOf, 99), [
    { accountId: 1, mailboxId: null },
    { accountId: 2, mailboxId: null },
  ]);
  assert.deepEqual(scopeTargets("account", folder({ accountId: null }), [1], inboxOf, null), []);
});

test("targets in a view: every Inbox for Current folder, every account otherwise", () => {
  const ctx = folder({ view: "inboxes", mailboxId: null });
  // An account without an Inbox is left out.
  assert.deepEqual(scopeTargets("folder", ctx, [1, 2, 3], inboxOf, null), [
    { accountId: 1, mailboxId: 10 },
    { accountId: 2, mailboxId: 20 },
  ]);
  assert.deepEqual(scopeTargets("all", folder({ view: "unread", mailboxId: null }), [1, 2], inboxOf, 7), [
    { accountId: 1, mailboxId: null },
    { accountId: 2, mailboxId: null },
  ]);
});

test("a target's folder replaces the Folder filter; the chip shows for This account only", () => {
  assert.deepEqual(targetFilters({ unread: true, mailboxId: 5 }, { accountId: 2, mailboxId: null }), { unread: true });
  assert.deepEqual(targetFilters({ unread: true }, { accountId: 1, mailboxId: 6 }), { unread: true, mailboxId: 6 });
  // Unchanged when they agree, so a search of one account sends what it always sent.
  const same = { flagged: true };
  assert.equal(targetFilters(same, { accountId: 1, mailboxId: null }), same);
  assert.equal(folderFilterShown("account"), true);
  assert.equal(folderFilterShown("folder"), false);
  assert.equal(folderFilterShown("all"), false);
});

test("server results join the list once, newest first, with their account", () => {
  const row = (id, receivedAt, accountId) => ({ id, receivedAt, ...(accountId ? { accountId } : {}) });
  const shown = [row(1, 300, 1), row(2, 100, 2)];
  const merged = addResults(shown, withAccount([row(2, 100), row(3, 200)], 2));
  assert.deepEqual(
    merged.map((r) => [r.id, r.accountId]),
    [
      [1, 1],
      [3, 2],
      [2, 2],
    ],
  );
  // A row that already has its account keeps it.
  assert.equal(withAccount([row(4, 1, 1)], 2)[0].accountId, 1);
});

test("the note names the accounts whose server could not be searched", () => {
  assert.equal(serverFailedNote([], 3), null);
  assert.equal(serverFailedNote(["Work"], 1), "Showing messages on this computer only; the server could not be searched.");
  assert.equal(
    serverFailedNote(["Personal"], 2),
    "Showing messages on this computer only for Personal; its server could not be searched.",
  );
  assert.equal(
    serverFailedNote(["A", "B", "C"], 3),
    "Showing messages on this computer only for A, B and C; their servers could not be searched.",
  );
});

test("the results line says where the search looked", () => {
  assert.equal(scopePhrase("account", null, false, null), " in all folders");
  assert.equal(scopePhrase("account", null, true, null), "");
  assert.equal(scopePhrase("folder", "Projects", false, null), " in Projects");
  assert.equal(scopePhrase("folder", null, false, "inboxes"), " in All Inboxes");
  assert.equal(scopePhrase("all", null, false, null), " in all accounts");
});

test("a saved search keeps All accounts and drops the folder with it", () => {
  const all = savedSearch("s-1", "Budget", "budget", { mailboxId: 4, unread: true }, "any", "all");
  assert.equal(all.scope, "all");
  assert.deepEqual(all.filters, { unread: true });
  const mine = savedSearch("s-2", "Budget", "budget", { mailboxId: 4 }, "any");
  assert.equal(mine.scope, undefined);
  assert.deepEqual(mine.filters, { mailboxId: 4 });
});

test("a view of one account (Unread Mail) searches that account only", () => {
  const ctx = { view: "unread", mailboxId: null, accountId: 2, allOffered: false, viewOnly: 2 };
  assert.deepEqual(scopeChoices(ctx), ["account"]);
  assert.equal(defaultScope(ctx), "account");
  assert.deepEqual(scopeTargets("account", ctx, [1, 2], () => null, null), [{ accountId: 2, mailboxId: null }]);
  assert.deepEqual(scopeChoices({ ...ctx, viewOnly: null }), ["all"]);
});
