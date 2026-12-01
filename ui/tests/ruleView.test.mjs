// Unit tests for the words of View rule (card ux-68); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { copyName, notCopiedText, roStrip } from "../src/lib/ruleView.ts";

test("the strip gives the reason and what the list can still do", () => {
  assert.deepEqual(roStrip("Forwarding is set up in webmail.", true), {
    title: "Read only. Forwarding is set up in webmail.",
    text: "You can move, turn off or delete this rule in the list. To change it, use webmail.",
  });
  assert.equal(roStrip(null, false).title, "Read only.");
  assert.equal(roStrip("  ", false).title, "Read only.");
  assert.equal(roStrip(null, false).text, "You can move or delete this rule in the list. To change it, use webmail.");
});

test("a copy is named after the rule", () => {
  assert.equal(copyName("Forward deliveries to Duc"), "Forward deliveries to Duc (copy)");
});

test("the line above a copy names what it leaves out", () => {
  assert.equal(notCopiedText([]), null);
  assert.equal(
    notCopiedText(["forwarding to duc.pham@example.test"]),
    "Not copied: forwarding to duc.pham@example.test. It stays in the original rule.",
  );
  assert.equal(notCopiedText(["dates", "an automatic reply"]), "Not copied: dates and an automatic reply. They stay in the original rule.");
  assert.equal(notCopiedText(["a", "b", "c"]), "Not copied: a, b and c. They stay in the original rule.");
});
