// Unit tests for the Unsubscribe confirmation (card ux-59); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { unsubscribeDone, unsubscribeQuestion } from "../src/lib/unsubscribe.ts";

test("the question names the domain and what happens, per kind", () => {
  const one = unsubscribeQuestion({ kind: "oneClick", domain: "list.example.test" });
  assert.equal(one.title, "Unsubscribe from list.example.test?");
  assert.match(one.text, /request to list\.example\.test/);
  assert.equal(one.action, "Unsubscribe");

  const mail = unsubscribeQuestion({ kind: "mail", domain: "example.test", to: "leave@example.test", subject: "unsubscribe weekly" });
  assert.equal(mail.title, "Unsubscribe from example.test?");
  assert.match(mail.text, /"unsubscribe weekly" to leave@example\.test/);
  assert.match(mail.text, /Outbox/);
  assert.equal(mail.action, "Send message");
  assert.equal(mail.detail, null);
  const withBody = unsubscribeQuestion({ kind: "mail", domain: "example.test", to: "leave@example.test", subject: "x", body: "unsubscribe list\nnow" });
  assert.match(withBody.text, /with the text below/);
  assert.equal(withBody.detail, "unsubscribe list\nnow");

  const page = unsubscribeQuestion({ kind: "page", domain: "u.example.test" });
  assert.match(page.text, /opens in your browser/);
  assert.equal(page.action, "Open page");
});

test("the header says what was done", () => {
  assert.equal(unsubscribeDone({ kind: "oneClick", domain: "x.example.test" }), "Unsubscribe request sent");
  assert.equal(unsubscribeDone({ kind: "mail", domain: "x.example.test" }), "Unsubscribe message queued");
  assert.equal(unsubscribeDone({ kind: "page", domain: "x.example.test" }), "Unsubscribe page opened");
});

test("a target unrelated to the sender's domain is named in the text", () => {
  const offer = { kind: "oneClick", domain: "other.example.net" };
  assert.match(unsubscribeQuestion(offer, "News.Example.Test").text, /not the sender's domain \(news\.example\.test\)/);
  // The same domain, a subdomain or a parent domain is related.
  for (const sender of ["other.example.net", "example.net", "mail.other.example.net"]) {
    assert.doesNotMatch(unsubscribeQuestion(offer, sender).text, /not the sender's/, sender);
  }
  assert.doesNotMatch(unsubscribeQuestion(offer, null).text, /not the sender's/);
});
