import assert from "node:assert/strict";
import test from "node:test";

import { bodyForTemplate, filterItems, findTrigger, mergeAddresses, ofKind, preview } from "../src/lib/templates.ts";

const item = (over) => ({
  id: 1,
  accountId: 1,
  kind: "template",
  name: "Weekly status",
  subject: "Status",
  html: "<p>Hi</p>",
  to: "",
  cc: "",
  bcc: "",
  trigger: null,
  updated: 0,
  ...over,
});

test("recipients are added without repeating one that is there", () => {
  assert.equal(mergeAddresses("", "a@example.test"), "a@example.test");
  assert.equal(
    mergeAddresses("Ann <ann@example.test>", "ANN@example.test, Bob <bob@example.test>"),
    "Ann <ann@example.test>, Bob <bob@example.test>",
  );
  assert.equal(mergeAddresses("a@example.test", ""), "a@example.test");
  assert.equal(
    mergeAddresses('"Lee, Kim" <kim@example.test>', "kim@example.test; new@example.test"),
    '"Lee, Kim" <kim@example.test>, new@example.test',
  );
});

test("a trigger is found only as a word of its own, longest first", () => {
  const triggers = [";ty", ";tyvm", "sig"];
  assert.equal(findTrigger("Hello ;ty", triggers), ";ty");
  assert.equal(findTrigger(";ty", triggers), ";ty");
  assert.equal(findTrigger("Hello x;ty", triggers), null);
  assert.equal(findTrigger("Hello ;tyvm", triggers), ";tyvm");
  assert.equal(findTrigger("my SIG", triggers), "sig");
  assert.equal(findTrigger("Hello", triggers), null);
  assert.equal(findTrigger("Hello ", triggers), null);
});

test("the menu filter needs every word", () => {
  const items = [item({ name: "Weekly status" }), item({ id: 2, name: "Thanks", subject: "", kind: "quick-text", trigger: ";ty" })];
  assert.deepEqual(filterItems(items, "").length, 2);
  assert.deepEqual(filterItems(items, "week stat").map((t) => t.id), [1]);
  assert.deepEqual(filterItems(items, ";TY").map((t) => t.id), [2]);
  assert.deepEqual(filterItems(items, "nothing"), []);
});

test("a preview is one line of plain text", () => {
  assert.equal(preview("<p>Hello <b>team</b></p><p>Next &amp; last</p>"), "Hello team Next & last");
  assert.equal(preview("<p>" + "x".repeat(200) + "</p>", 10), "xxxxxxxxx…");
});

test("items are split by kind and a body loses empty edges", () => {
  const items = [item(), item({ id: 2, kind: "quick-text" })];
  assert.equal(ofKind(items, "quick-text").length, 1);
  assert.equal(bodyForTemplate("<p></p><p>Text</p><p></p>"), "<p>Text</p>");
});
