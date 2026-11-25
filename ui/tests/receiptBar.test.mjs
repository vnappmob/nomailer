// Unit tests for the wording of the read-receipt bar (security review: the
// bar names who gets the receipt and warns when that is not the sender).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { receiptNotice } from "../src/lib/receiptBar.ts";

test("the bar names the address when the receipt goes to the sender", () => {
  const n = receiptNotice({ state: "ask", to: ["alice@example.test"], elsewhere: false });
  assert.equal(n.warn, false);
  assert.equal(
    n.text,
    "The sender asked to be notified when you read this message. The receipt goes to alice@example.test.",
  );
});

test("the bar warns when the receipt would go somewhere else", () => {
  const n = receiptNotice({ state: "ask", to: ["tracker@other.example", "b@other.example"], elsewhere: true });
  assert.equal(n.warn, true);
  assert.equal(
    n.text,
    "This message asks for a read receipt to tracker@other.example and b@other.example, which is not the sender's address.",
  );
});

test("an answer without addresses keeps the plain sentence", () => {
  const n = receiptNotice({ state: "ask", to: [], elsewhere: false });
  assert.equal(n.text, "The sender asked to be notified when you read this message.");
  assert.equal(n.warn, false);
});
