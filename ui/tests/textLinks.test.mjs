// Unit tests for links in plain-text messages (card ux-140). Run with
// `npm --prefix ui test`; the action itself is checked in WebKit
// (`ui/e2e/ux-140.spec.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { followLink, setLinkFollower } from "../src/lib/frameLinks.ts";
import { PRINT_STYLE } from "../src/lib/printDoc.ts";
import { clickOpens } from "../src/lib/textLinks.ts";

const click = (detail, extra = {}) => ({ type: "click", button: 0, detail, ...extra });

test("a click opens; the end of a selection and a double click do not", () => {
  assert.equal(clickOpens(click(1), false), true);
  assert.equal(clickOpens(click(1), true), false);
  assert.equal(clickOpens(click(2), true), false);
  // A click made by assistive technology, also with text selected elsewhere.
  assert.equal(clickOpens(click(0), true), true);
  assert.equal(clickOpens({ type: "auxclick", button: 1, detail: 1 }, false), true);
  assert.equal(clickOpens({ type: "auxclick", button: 2, detail: 1 }, false), false);
});

test("a click goes to the window's follower, and nowhere without one", () => {
  const seen = [];
  followLink("https://example.test/");
  setLinkFollower((href) => seen.push(href));
  followLink("https://example.test/a");
  setLinkFollower(null);
  followLink("https://example.test/b");
  assert.deepEqual(seen, ["https://example.test/a"]);
});

test("a link added around an address prints as text", () => {
  assert.match(PRINT_STYLE, /a\[data-nomailer-address\]\{color:inherit!important;text-decoration:none!important\}/);
});
