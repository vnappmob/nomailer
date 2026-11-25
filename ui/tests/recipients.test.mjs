// Unit tests for the recipient field's text handling; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addRecipients,
  formatRecipient,
  formatRecipients,
  parseRecipients,
  validEmail,
} from "../src/lib/recipients.ts";

test("a field is split on commas and semicolons outside quotes and brackets", () => {
  const list = parseRecipients('Lan Nguyen <lan@example.test>; "Doe, Jo" <jo@example.test>, bare@example.test,');
  assert.deepEqual(
    list.map((r) => [r.name, r.email, r.valid]),
    [
      ["Lan Nguyen", "lan@example.test", true],
      ["Doe, Jo", "jo@example.test", true],
      [null, "bare@example.test", true],
    ],
  );
});

test("text that is not an address stays visible and invalid", () => {
  const [r] = parseRecipients("lan");
  assert.equal(r.valid, false);
  assert.equal(formatRecipient(r), "lan");
  assert.equal(validEmail("a@b"), true);
  assert.equal(validEmail("a b@c.test"), false);
  assert.equal(validEmail("a@@c.test"), false);
});

test("formatting round-trips through parsing", () => {
  const text = '"Doe, Jo" <jo@example.test>, Lan <lan@example.test>, x@example.test';
  assert.equal(formatRecipients(parseRecipients(text)), text);
});

test("adding skips addresses already present, ignoring case", () => {
  const list = parseRecipients("a@example.test");
  const out = addRecipients(list, [
    { name: "A", email: "A@Example.test", valid: true },
    { name: null, email: "b@example.test", valid: true },
  ]);
  assert.deepEqual(out.map((r) => r.email), ["a@example.test", "b@example.test"]);
});
