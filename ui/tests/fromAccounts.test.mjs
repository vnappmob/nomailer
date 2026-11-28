// Unit tests for the composer's From choices across accounts (card ux-10);
// run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  accountOf,
  allIdentities,
  fromLabel,
  groupLabel,
  initialIdentity,
  loadFromGroups,
  showGroups,
} from "../src/lib/fromAccounts.ts";

const identity = (id, email, name = null) => ({ id, name, email, htmlSignature: "", replySignature: null });

function source(accounts, identities, failing = []) {
  const asked = [];
  return {
    asked,
    async listAccounts() {
      if (accounts === null) throw new Error("no accounts");
      return accounts;
    },
    async listIdentities(id) {
      asked.push(id);
      if (failing.includes(id)) throw new Error(`account ${id} failed`);
      return identities[id] ?? [];
    },
  };
}

const home = { id: 1, name: "Home", username: "a@home.example.test", isDefault: true };
const work = { id: 2, name: "Work", username: "a@work.example.test", isDefault: false };
const empty = { id: 3, name: "New", username: "a@new.example.test", isDefault: false };

test("every account with identities is a group, in the order of the account list", async () => {
  const groups = await loadFromGroups(
    source([home, work, empty], { 1: [identity(10, "a@home.example.test")], 2: [identity(20, "a@work.example.test"), identity(21, "sales@work.example.test")] }),
    2,
  );
  assert.deepEqual(
    groups.map((g) => [g.accountId, g.accountName, g.identities.map((i) => i.id)]),
    [
      [1, "Home", [10]],
      [2, "Work", [20, 21]],
    ],
  );
  assert.equal(showGroups(groups), true);
  assert.deepEqual(allIdentities(groups).map((i) => i.id), [10, 20, 21]);
});

test("one account shows a flat list", async () => {
  const groups = await loadFromGroups(source([home], { 1: [identity(10, "a@home.example.test")] }), 1);
  assert.equal(showGroups(groups), false);
});

test("another account that fails is left out; the draft's own account must load", async () => {
  const groups = await loadFromGroups(source([home, work], { 1: [identity(10, "x@example.test")] }, [2]), 1);
  assert.deepEqual(groups.map((g) => g.accountId), [1]);
  await assert.rejects(loadFromGroups(source([home, work], {}, [1]), 1), /account 1 failed/);
});

test("the draft's account is asked even when the account list cannot be read", async () => {
  const s = source(null, { 2: [identity(20, "w@example.test")] });
  const groups = await loadFromGroups(s, 2);
  assert.deepEqual(s.asked, [2]);
  assert.equal(groupLabel(groups[0]), "w@example.test");
});

test("an identity leads to its account", () => {
  const groups = [
    { accountId: 1, accountName: "Home", identities: [identity(10, "h@example.test")] },
    { accountId: 2, accountName: "Work", identities: [identity(20, "w@example.test")] },
  ];
  assert.equal(accountOf(groups, 20), 2);
  assert.equal(accountOf(groups, 10), 1);
  assert.equal(accountOf(groups, 99), null);
  assert.equal(accountOf(groups, null), null);
  // The draft's identity when offered, else its account's first, never another account's.
  assert.equal(initialIdentity(groups, 2, 20), 20);
  assert.equal(initialIdentity(groups, 2, null), 20);
  assert.equal(initialIdentity(groups, 2, 10), 20);
  assert.equal(initialIdentity(groups, 5, 10), null);
});

test("labels", () => {
  assert.equal(fromLabel(identity(1, "a@example.test", "Alice")), "Alice <a@example.test>");
  assert.equal(fromLabel(identity(1, "a@example.test", "a@example.test")), "a@example.test");
  assert.equal(fromLabel(identity(1, "a@example.test")), "a@example.test");
  assert.equal(groupLabel({ accountId: 1, accountName: " Work ", identities: [] }), "Work");
  assert.equal(groupLabel({ accountId: 1, accountName: "", identities: [] }), "Account");
});

test("an account without mail is not asked for identities (D59)", async () => {
  const holidays = { id: 4, name: "Holidays", username: "", isDefault: false, mail: false, calendar: true, contacts: false };
  const s = source([home, holidays], { 1: [identity(10, "a@home.example.test")] });
  const groups = await loadFromGroups(s, 1);
  assert.deepEqual(
    groups.map((g) => g.accountId),
    [1],
  );
  assert.deepEqual(s.asked, [1]);
});
