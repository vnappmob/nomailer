// Unit tests for the choice of the message that opens with a folder (card ux-29). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { loadLastOpened, parseWhenOpens, pickOnOpen, rememberOpened } from "../src/lib/openFolder.ts";

// Sorted oldest first on purpose: "first" and "newest" must differ.
const rows = [
  { id: 1, receivedAt: 100 },
  { id: 2, receivedAt: 300 },
  { id: 3, receivedAt: 200 },
];
const base = {
  choice: "newest",
  readingPane: true,
  rows,
  multiple: false,
  searching: false,
  opensComposer: false,
  remembered: null,
  visitedThisRun: false,
};
const pick = (o) => pickOnOpen({ ...base, ...o })?.id ?? null;

test("newest is the latest by date whatever the order of the list", () => assert.equal(pick({}), 2));
test("first is the top row of the list as sorted", () => assert.equal(pick({ choice: "first" }), 1));
test("none opens nothing", () => assert.equal(pick({ choice: "none" }), null));

test("last is the remembered message when the list still has it", () => assert.equal(pick({ choice: "last", remembered: 3 }), 3));
test("last falls back to the newest when the message is gone or never set", () => {
  assert.equal(pick({ choice: "last", remembered: 99 }), 2);
  assert.equal(pick({ choice: "last", remembered: null }), 2);
});

test("newest and first return to the remembered message in a folder visited in this run", () => {
  assert.equal(pick({ choice: "newest", remembered: 3, visitedThisRun: true }), 3);
  assert.equal(pick({ choice: "first", remembered: 3, visitedThisRun: true }), 3);
  assert.equal(pick({ choice: "newest", remembered: 3, visitedThisRun: false }), 2);
  assert.equal(pick({ choice: "newest", remembered: 99, visitedThisRun: true }), 2);
});

test("nothing opens with the reading pane off, several selected, a typed search, Drafts or an empty list", () => {
  for (const choice of ["newest", "first", "last"]) {
    assert.equal(pick({ choice, remembered: 3, readingPane: false }), null);
    assert.equal(pick({ choice, remembered: 3, multiple: true }), null);
    assert.equal(pick({ choice, remembered: 3, searching: true }), null);
    assert.equal(pick({ choice, remembered: 3, opensComposer: true }), null);
    assert.equal(pick({ choice, remembered: 3, rows: [] }), null);
  }
});

test("rows without a date are older than rows with one", () => {
  assert.equal(pick({ rows: [{ id: 5, receivedAt: null }, { id: 6, receivedAt: 1 }] }), 6);
  assert.equal(pick({ rows: [{ id: 5, receivedAt: null }, { id: 6, receivedAt: null }] }), 5);
});

test("a stored choice that is not one of the four is the default", () => {
  assert.equal(parseWhenOpens("last"), "last");
  assert.equal(parseWhenOpens("bogus"), "newest");
  assert.equal(parseWhenOpens(null), "newest");
});

test("the memory keeps the latest message per folder and survives a reload", () => {
  const store = new Map();
  const storage = () => ({ getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) });
  let list = loadLastOpened(storage);
  assert.deepEqual(list, []);
  list = rememberOpened(storage, list, "m:1", 10);
  list = rememberOpened(storage, list, "m:2", 20);
  list = rememberOpened(storage, list, "m:1", 11);
  assert.deepEqual(loadLastOpened(storage), [["m:2", 20], ["m:1", 11]]);
});

test("the memory is bounded and ignores damaged data", () => {
  const store = new Map([["lastOpenedMessages", "{not json"]]);
  const storage = () => ({ getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) });
  assert.deepEqual(loadLastOpened(storage), []);
  let list = [];
  for (let i = 0; i < 400; i++) list = rememberOpened(storage, list, `m:${i}`, i);
  assert.equal(list.length, 300);
  assert.equal(list[0][0], "m:100");
});
