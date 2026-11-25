// Unit tests for favourite folders; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { favouriteFolders, favouritesKey, loadFavourites, saveFavourites, toggleFavourite } from "../src/lib/favourites.ts";

function memory(initial = {}) {
  const data = new Map(Object.entries(initial));
  return { getItem: (k) => (data.has(k) ? data.get(k) : null), setItem: (k, v) => data.set(k, String(v)), data };
}

const box = (id, name) => ({ id, name, role: null, parentId: null, total: null, unread: null, listComplete: true });

test("favourites are kept per account", () => {
  const s = memory();
  saveFavourites(() => s, 1, [3, 4]);
  saveFavourites(() => s, 2, [9]);
  assert.deepEqual(loadFavourites(() => s, 1), [3, 4]);
  assert.deepEqual(loadFavourites(() => s, 2), [9]);
  assert.deepEqual(loadFavourites(() => s, 3), []);
});

test("unreadable, malformed or duplicated stored values give a clean list", () => {
  assert.deepEqual(loadFavourites(() => memory({ [favouritesKey(1)]: "not json" }), 1), []);
  assert.deepEqual(loadFavourites(() => memory({ [favouritesKey(1)]: '{"a":1}' }), 1), []);
  assert.deepEqual(loadFavourites(() => memory({ [favouritesKey(1)]: '[1,"x",2,1,null,2.5]' }), 1), [1, 2]);
  const broken = () => {
    throw new Error("blocked");
  };
  assert.deepEqual(loadFavourites(broken, 1), []);
  assert.doesNotThrow(() => saveFavourites(broken, 1, [1]));
});

test("toggling adds at the end and removes", () => {
  assert.deepEqual(toggleFavourite([1, 2], 3), [1, 2, 3]);
  assert.deepEqual(toggleFavourite([1, 2, 3], 2), [1, 3]);
});

test("folders that no longer exist drop out, the order of the list stays", () => {
  const boxes = [box(1, "Inbox"), box(2, "Vendors"), box(5, "Archive")];
  assert.deepEqual(
    favouriteFolders([5, 7, 1], boxes).map((m) => m.name),
    ["Archive", "Inbox"],
  );
});
