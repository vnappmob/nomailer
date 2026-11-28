// Unit tests for the recipient collapse rule (card ux-52); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { COLLAPSE_ABOVE, SHOWN_COLLAPSED, recipientView } from "../src/lib/recipientCollapse.ts";

const list = (n) => Array.from({ length: n }, (_, i) => i);

test("a field at the threshold is shown whole", () => {
  const v = recipientView(list(COLLAPSE_ABOVE), false);
  assert.equal(v.shown.length, COLLAPSE_ABOVE);
  assert.equal(v.hidden, 0);
  assert.equal(v.collapsible, false);
});

test("a field one over the threshold collapses to the first five", () => {
  const v = recipientView(list(COLLAPSE_ABOVE + 1), false);
  assert.deepEqual(v.shown, list(SHOWN_COLLAPSED));
  assert.equal(v.hidden, COLLAPSE_ABOVE + 1 - SHOWN_COLLAPSED);
  assert.equal(v.collapsible, true);
});

test("300 addresses hide 295 and expand to all", () => {
  assert.equal(recipientView(list(300), false).hidden, 295);
  const open = recipientView(list(300), true);
  assert.equal(open.shown.length, 300);
  assert.equal(open.hidden, 0);
  assert.equal(open.collapsible, true);
});

test("empty and short fields never collapse", () => {
  assert.equal(recipientView([], false).collapsible, false);
  assert.equal(recipientView(list(1), true).shown.length, 1);
});
