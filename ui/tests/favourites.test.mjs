// Unit tests for favourites across accounts (card ux-42, D56); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  FAVOURITES_KEY,
  isFavourite,
  legacyFavouritesKey,
  loadFavourites,
  migrateFavourites,
  saveFavourites,
  shownFavourites,
  toggleFavourite,
  withoutRemovedAccounts,
} from "../src/lib/favourites.ts";
import { FLAGGED, shownSearchFolders } from "../src/lib/housekeeping.ts";
import { paneAccounts } from "../src/lib/railFilter.ts";

function memory(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem: (k) => (data.has(k) ? data.get(k) : null),
    setItem: (k, v) => data.set(k, String(v)),
    removeItem: (k) => data.delete(k),
    data,
  };
}

const box = (id, name) => ({ id, name, role: null, parentId: null, total: null, unread: null, listComplete: true });
const acct = (id, parentId = null) => ({ id, parentId, name: `A${id}`, username: `a${id}@example.test` });

test("the list is one for the device and keeps its order", () => {
  const s = memory();
  saveFavourites(() => s, [{ account: 2, folder: 9 }, { view: "unread" }, { account: 1, folder: 3 }]);
  assert.deepEqual(loadFavourites(() => s), [{ account: 2, folder: 9 }, { view: "unread" }, { account: 1, folder: 3 }]);
});

test("unreadable, malformed or duplicated stored values give a clean list", () => {
  assert.deepEqual(loadFavourites(() => memory({ [FAVOURITES_KEY]: "not json" })), []);
  assert.deepEqual(loadFavourites(() => memory({ [FAVOURITES_KEY]: '{"a":1}' })), []);
  const raw = '[{"account":1,"folder":2},{"account":1,"folder":2},{"view":"nope"},{"view":"flagged"},{"account":"x","folder":1},null,3]';
  assert.deepEqual(loadFavourites(() => memory({ [FAVOURITES_KEY]: raw })), [{ account: 1, folder: 2 }, { view: "flagged" }]);
  const broken = () => {
    throw new Error("blocked");
  };
  assert.deepEqual(loadFavourites(broken), []);
  assert.doesNotThrow(() => saveFavourites(broken, [{ view: "inboxes" }]));
});

test("toggling adds at the end and removes", () => {
  const a = { account: 1, folder: 1 };
  const b = { view: "inboxes" };
  assert.deepEqual(toggleFavourite([a], b), [a, b]);
  assert.deepEqual(toggleFavourite([a, b], a), [b]);
  assert.equal(isFavourite([a, b], { view: "inboxes" }), true);
  assert.equal(isFavourite([a], { account: 2, folder: 1 }), false);
});

test("the old per-account lists are joined once in account order", () => {
  const s = memory({
    [legacyFavouritesKey(1)]: "[5,6]",
    [legacyFavouritesKey(2)]: "[7]",
    [legacyFavouritesKey(9)]: "[1]",
  });
  const list = migrateFavourites(() => s, [2, 1]);
  assert.deepEqual(list, [
    { account: 2, folder: 7 },
    { account: 1, folder: 5 },
    { account: 1, folder: 6 },
  ]);
  assert.equal(s.getItem(legacyFavouritesKey(1)), null);
  assert.equal(s.getItem(legacyFavouritesKey(2)), null);
  assert.deepEqual(loadFavourites(() => s), list);
  // A second run reads the new list and touches nothing.
  s.setItem(legacyFavouritesKey(1), "[99]");
  assert.deepEqual(migrateFavourites(() => s, [2, 1]), list);
});

test("migration with nothing stored writes an empty list; a broken old list is skipped", () => {
  const s = memory({ [legacyFavouritesKey(1)]: "oops" });
  assert.deepEqual(migrateFavourites(() => s, [1, 2]), []);
  assert.equal(s.getItem(FAVOURITES_KEY), "[]");
});

test("entries of removed accounts drop out; the same list comes back when nothing does", () => {
  const list = [{ account: 1, folder: 1 }, { view: "unread" }, { account: 3, folder: 4 }];
  assert.deepEqual(withoutRemovedAccounts(list, [1, 2]), [{ account: 1, folder: 1 }, { view: "unread" }]);
  assert.equal(withoutRemovedAccounts(list, [1, 2, 3]), list);
});

test("shown favourites: missing folders drop out, the filter keeps its accounts, views need the section", () => {
  const accounts = [acct(1), acct(2), acct(3, 2)];
  const folders = { 1: [box(10, "Inbox")], 2: [box(20, "Inbox")], 3: [box(30, "Shared")] };
  const of = (id) => folders[id] ?? [];
  const list = [{ account: 2, folder: 20 }, { view: "inboxes" }, { account: 1, folder: 10 }, { account: 1, folder: 99 }, { account: 3, folder: 30 }];
  const all = shownFavourites(list, paneAccounts(accounts, null), of, true);
  assert.deepEqual(
    all.map((f) => ("view" in f ? f.view : `${f.account.id}:${f.folder.name}`)),
    ["2:Inbox", "inboxes", "1:Inbox", "3:Shared"],
  );
  const filtered = shownFavourites(list, paneAccounts(accounts, 2), of, false);
  assert.deepEqual(
    filtered.map((f) => ("view" in f ? f.view : `${f.account.id}:${f.folder.name}`)),
    ["2:Inbox", "3:Shared"],
  );
  assert.deepEqual(shownFavourites(list, paneAccounts(accounts, null), of, false).some((f) => "view" in f), false);
});

test("search folders span the accounts shown, in their order, built-ins can be left out", () => {
  const accounts = [acct(2), acct(1)];
  const mine = { id: "s-1", name: "Invoices", text: "invoice", filters: {}, date: "any" };
  const of = (id) => (id === 1 ? [FLAGGED, mine] : [FLAGGED]);
  assert.deepEqual(
    shownSearchFolders(accounts, of, false).map((r) => `${r.account.id}:${r.search.id}`),
    ["2:flagged", "1:flagged", "1:s-1"],
  );
  assert.deepEqual(
    shownSearchFolders(accounts, of, true).map((r) => `${r.account.id}:${r.search.id}`),
    ["1:s-1"],
  );
  assert.deepEqual(
    shownSearchFolders(paneAccounts([acct(1), acct(2)], 2), of, false).map((r) => r.account.id),
    [2],
  );
});
