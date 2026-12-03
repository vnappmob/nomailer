// Unit tests for the sentences of CalDAV and CardDAV accounts (card p5-15).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { domainOf, foundHosts, hostList, lookedLines, serverSummary, urlProblem, viaText } from "../src/lib/dav.ts";
import { calendarOnly } from "../src/lib/subscriptions.ts";

test("hosts are listed once each", () => {
  assert.deepEqual(foundHosts({ calHost: "dav.example.test", cardHost: "dav.example.test" }), ["dav.example.test"]);
  assert.deepEqual(foundHosts({ calHost: "caldav.example.test", cardHost: "contacts.example.test" }), [
    "caldav.example.test",
    "contacts.example.test",
  ]);
  assert.deepEqual(foundHosts({ calHost: null, cardHost: "c.example.test" }), ["c.example.test"]);
  assert.equal(hostList(["a.example.test", "b.example.test"]), "a.example.test and b.example.test");
});

test("how the server was found", () => {
  assert.equal(viaText("srv", "example.test"), "Found through the DNS records of example.test.");
  assert.equal(viaText("well-known", "example.test"), "Found through the web server of example.test.");
  assert.equal(viaText("mail-host", "example.test", "mail.example.test"), "Found through the mail server, mail.example.test.");
  assert.equal(viaText("manual", "x"), "At the server address you entered.");
  assert.deepEqual(
    lookedLines({ looked: [{ dns: "example.test", url: null }, { dns: null, url: "https://example.test/.well-known/caldav" }] }),
    ["DNS records of example.test", "https://example.test/.well-known/caldav"],
  );
});

test("server URLs must be https", () => {
  assert.equal(urlProblem(""), null);
  assert.equal(urlProblem("https://dav.example.test/"), null);
  assert.match(urlProblem("http://dav.example.test/") ?? "", /not secure/);
  assert.match(urlProblem("dav.example.test") ?? "", /https:\/\//);
});

test("the Server tab summary and the domain", () => {
  const dav = { calendars: "https://d.example.test/c/", contacts: null, address: "u@example.test", via: "srv" };
  assert.equal(serverSummary(dav, "example.test"), "Found from u@example.test through the DNS records of example.test. Calendars only.");
  assert.equal(serverSummary({ ...dav, via: "manual", contacts: "x" }, ""), "Set up with a server address you entered. Calendars and contacts.");
  assert.equal(domainOf(" U@Example.Test"), "example.test");
});

test("a DAV account with calendars only is not a subscription", () => {
  assert.equal(calendarOnly({ mail: false, calendar: true, contacts: false }), true);
  assert.equal(calendarOnly({ mail: false, calendar: true, contacts: false, dav: { address: "a" } }), false);
});
