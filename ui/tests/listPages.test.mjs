import assert from "node:assert/strict";
import test from "node:test";
import { readMore, readPages } from "../src/lib/listPages.ts";

const rows = (from, to) => Array.from({ length: to - from }, (_, i) => ({ id: from + i }));
const store = (all) => async (offset, limit) => all.slice(offset, offset + limit);

test("the next page starts after the rows shown", async () => {
  const all = rows(0, 25);
  assert.deepEqual(await readMore(store(all), all.slice(0, 10), 10), { rows: rows(10, 20), more: true });
  assert.deepEqual(await readMore(store(all), all.slice(0, 20), 10), { rows: rows(20, 25), more: false });
});

test("a page that only repeats rows is passed over", async () => {
  const all = rows(0, 30);
  // Ten rows arrived on top since the list was read.
  assert.deepEqual((await readMore(store(all), all.slice(10, 20), 10)).rows, rows(20, 30));
});

test("a list is read again as long as it was, and not when nobody waits for it", async () => {
  const all = rows(0, 1200);
  const again = await readPages(store(all), () => 700, () => true);
  assert.equal(again.rows.length, 700);
  assert.equal(again.more, true);
  assert.equal(await readPages(store(all), () => 700, () => false), null);
});
