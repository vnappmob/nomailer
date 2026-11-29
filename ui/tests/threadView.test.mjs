// Unit tests for the conversation view's expand rule and memory (ux-03, T2); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  SHORT_THREAD,
  conversationKey,
  defaultExpanded,
  expandedSet,
  forgetAll,
  headClickToggles,
  openingMessage,
  recall,
  remember,
  setAll,
  unreadOnOpen,
} from "../src/lib/threadView.ts";

const rows = (n, unread = []) =>
  Array.from({ length: n }, (_, i) => ({ id: 100 + i, subject: null, from: [], receivedAt: i, unread: unread.includes(i), flagged: false, preview: null }));

test("a short conversation opens fully expanded", () => {
  assert.equal(SHORT_THREAD, 3);
  assert.deepEqual([...defaultExpanded(rows(3))], [100, 101, 102]);
});

test("a longer one opens with the newest and the unread messages expanded", () => {
  assert.deepEqual([...defaultExpanded(rows(6, [1, 3]))].sort(), [101, 103, 105]);
  assert.deepEqual([...defaultExpanded(rows(4))], [103]);
});

test("the user's choices win over the rule", () => {
  const r = rows(6, [2]);
  const open = expandedSet(r, new Map([[100, true], [105, false]]));
  assert.deepEqual([...open], [100, 102]);
  assert.deepEqual([...expandedSet(r, setAll(r, true))].length, 6);
  assert.deepEqual([...expandedSet(r, setAll(r, false))], []);
});

test("the view opens at the first unread message, else the newest", () => {
  assert.equal(openingMessage(rows(5, [2, 4])), 102);
  assert.equal(openingMessage(rows(5)), 104);
  assert.equal(openingMessage([]), null);
});

test("a conversation is keyed by its oldest message, so replies do not change it", () => {
  assert.equal(conversationKey(rows(3)), 100);
  assert.equal(conversationKey([...rows(3), { ...rows(1)[0], id: 200 }]), 100);
  assert.equal(conversationKey([]), null);
});

test("choices are remembered per conversation, as copies, and only some hundreds of them", () => {
  forgetAll();
  const choice = new Map([[101, true]]);
  remember(100, choice);
  choice.set(102, true);
  assert.deepEqual([...recall(100)], [[101, true]]);
  assert.equal(recall(999).size, 0);
  remember(100, new Map());
  assert.equal(recall(100).size, 0);
  for (let k = 0; k < 250; k += 1) remember(1000 + k, new Map([[1, true]]));
  assert.equal(recall(1000).size, 0, "the oldest are dropped");
  assert.equal(recall(1249).size, 1);
  forgetAll();
});

test("a click on a header: a collapsed message expands, an expanded one collapses only from empty space (ux-46)", () => {
  const click = (expanded, over = {}) =>
    headClickToggles({ expanded, onControl: false, onText: false, selecting: false, ...over });
  assert.equal(click(false), true);
  assert.equal(click(false, { onText: true }), true);
  assert.equal(click(true), true);
  assert.equal(click(true, { onText: true }), false);
});

test("a click that ends a drag, a double click, or one on a control never toggles (ux-46)", () => {
  for (const expanded of [false, true]) {
    for (const onText of [false, true]) {
      assert.equal(headClickToggles({ expanded, onText, onControl: false, selecting: true }), false);
      assert.equal(headClickToggles({ expanded, onText, onControl: true, selecting: false }), false);
    }
  }
});

test("only unread messages that open expanded are marked read on open (ux-58)", () => {
  // Five messages, 0, 1 and 4 unread: 4 is the newest and 1 is unread, so both open expanded; 0 too.
  assert.deepEqual(unreadOnOpen(rows(5, [0, 1, 4]), new Map()), [100, 101, 104]);
  // A read older message stays out, and a message the user collapsed is not marked.
  assert.deepEqual(unreadOnOpen(rows(5, [1]), new Map()), [101]);
  assert.deepEqual(unreadOnOpen(rows(5, [1, 4]), new Map([[101, false]])), [104]);
  // A short conversation opens fully expanded.
  assert.deepEqual(unreadOnOpen(rows(3, [0]), new Map()), [100]);
  assert.deepEqual(unreadOnOpen(rows(4), new Map()), []);
});
