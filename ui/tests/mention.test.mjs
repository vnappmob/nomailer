// Unit tests for @mention in the composer (card ux-97, D96).
import assert from "node:assert/strict";
import { test } from "node:test";
import { mentionCandidates, mentionNotice, mentionOrder, mentionQuery, mentionText } from "../src/lib/mention.ts";

test("@ and letters after a space or at the start are a mention being typed", () => {
  assert.deepEqual(mentionQuery("then the packing stock. @ma"), { query: "ma", length: 3 });
  assert.deepEqual(mentionQuery("@Mai V"), { query: "Mai V", length: 6 });
  assert.deepEqual(mentionQuery("(@lê"), { query: "lê", length: 3 });
  assert.equal(mentionQuery("write to lan@example"), null);
  assert.equal(mentionQuery("just @"), null);
  assert.equal(mentionQuery("@ma "), null);
  assert.equal(mentionQuery("@" + "a".repeat(41)), null);
});

test("people only, each address once, in the list's order", () => {
  const s = (kind, name, email) => ({ kind, name, email, detail: null, members: [] });
  const found = [
    s("recent", null, "mark@example.test"),
    s("group", "Managers", ""),
    s("list", "Marketing", "marketing@example.test"),
    s("directory", "Marta Ruiz", "marta.ruiz@example.test"),
    s("contact", "Mai Vo", "mai.vo@example.test"),
    s("recent", "Mai Vo", "MAI.VO@example.test"),
  ];
  const people = mentionCandidates(found);
  assert.deepEqual(people.map((p) => p.email), ["mark@example.test", "marta.ruiz@example.test", "mai.vo@example.test"]);
  assert.deepEqual(mentionOrder(people).map((p) => p.kind), ["contact", "directory", "recent"]);
});

test("the inserted text and the notice use the name, else the address", () => {
  assert.equal(mentionText({ name: "Mai Vo", email: "mai.vo@example.test" }), "@Mai Vo");
  assert.equal(mentionText({ name: null, email: "mark@example.test" }), "@mark@example.test");
  assert.equal(mentionNotice({ name: "Mai Vo", email: "x" }), "Mai Vo was added to To because you mentioned them.");
});
