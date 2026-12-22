// Unit tests for the link clicks of message frames (card ux-102). Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { guardLinks, setLinkFollower } from "../src/lib/frameLinks.ts";

/** A frame's document as far as `guardLinks` uses it. */
function frameDocument() {
  const listeners = {};
  return {
    listeners,
    addEventListener: (type, fn) => (listeners[type] ??= []).push(fn),
    fire(type, button, href) {
      let cancelled = false;
      const link = href === null ? null : { getAttribute: () => href };
      const event = { type, button, target: { closest: () => link }, preventDefault: () => (cancelled = true) };
      for (const fn of listeners[type] ?? []) fn(event);
      return cancelled;
    },
  };
}

test("a click and a middle click are cancelled and handed over as written", () => {
  const taken = [];
  setLinkFollower((href) => taken.push(href));
  const doc = frameDocument();
  guardLinks(doc);
  guardLinks(doc);
  assert.equal(doc.fire("click", 0, "https://example.test/a"), true);
  assert.equal(doc.fire("auxclick", 1, "index.html"), true);
  assert.deepEqual(taken, ["https://example.test/a", "index.html"]);
});

test("the right button and clicks beside a link are left alone", () => {
  const taken = [];
  setLinkFollower((href) => taken.push(href));
  const doc = frameDocument();
  guardLinks(doc);
  assert.equal(doc.fire("auxclick", 2, "https://example.test/a"), false);
  assert.equal(doc.fire("click", 0, null), false);
  assert.deepEqual(taken, []);
});

test("without a follower the webview keeps its links", () => {
  setLinkFollower(null);
  const doc = frameDocument();
  guardLinks(doc);
  assert.deepEqual(doc.listeners, {});
});
