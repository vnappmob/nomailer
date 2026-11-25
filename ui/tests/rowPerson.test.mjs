// Unit tests for the person line of a message list row (cards ux-15, ux-18);
// run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { personLine, recipientsText } from "../src/lib/rowPerson.ts";

const ann = { name: "Ann Lee", email: "ann@example.test" };
const bob = { name: "Bob", email: "bob@example.test" };
const cara = { name: null, email: "cara@example.test" };
const dan = { name: "Dan Ho", email: "dan@example.test" };
const me = { name: "Me", email: "me@example.test" };

function row(extra = {}) {
  return { id: 1, subject: "S", from: [me], to: [ann, bob, cara, dan], receivedAt: 1, unread: false, flagged: false, preview: null, ...extra };
}

test("recipients read as the first two names and the number of others", () => {
  assert.equal(recipientsText([ann]), "To: Ann Lee");
  assert.equal(recipientsText([ann, cara]), "To: Ann Lee, cara@example.test");
  assert.equal(recipientsText([ann, bob, cara]), "To: Ann Lee, Bob +1");
  assert.equal(recipientsText([ann, bob, cara, dan]), "To: Ann Lee, Bob +2");
  assert.equal(recipientsText([]), "(no recipients)");
});

test("Sent and Drafts folders show the recipients; other folders the sender", () => {
  const sent = personLine(row(), { role: "sent", search: false });
  assert.deepEqual(sent, { text: "To: Ann Lee, Bob +2", person: ann, draft: false });
  const drafts = personLine(row(), { role: "drafts", search: false });
  assert.deepEqual(drafts, { text: "To: Ann Lee, Bob +2", person: ann, draft: true });
  const inbox = personLine(row({ inSentOrDrafts: true }), { role: "inbox", search: false });
  assert.deepEqual(inbox, { text: "Me", person: me, draft: false });
  const plain = personLine(row(), { role: null, search: false });
  assert.equal(plain.text, "Me");
});

test("a draft without recipients says so", () => {
  const line = personLine(row({ to: [] }), { role: "drafts", search: false });
  assert.deepEqual(line, { text: "(no recipients)", person: undefined, draft: true });
});

test("search results show recipients only for mail in Sent or Drafts", () => {
  assert.equal(personLine(row(), { role: null, search: true }).text, "Me");
  assert.equal(personLine(row({ inSentOrDrafts: true }), { role: null, search: true }).text, "To: Ann Lee, Bob +2");
  const draft = personLine(row({ inSentOrDrafts: true, draft: true }), { role: null, search: true });
  assert.equal(draft.draft, true);
  // The $draft keyword marks a draft in any list.
  assert.equal(personLine(row({ draft: true }), { role: "inbox", search: false }).draft, true);
});

test("a row without sender or recipients has no person", () => {
  const line = personLine(row({ from: [], to: undefined }), { role: "inbox", search: false });
  assert.deepEqual(line, { text: "(unknown sender)", person: undefined, draft: false });
  // Rows from an older shell carry no `to`.
  assert.equal(personLine(row({ to: undefined }), { role: "sent", search: false }).text, "(no recipients)");
});
