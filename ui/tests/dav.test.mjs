// Unit tests for the sentences of CalDAV and CardDAV accounts (card p5-15).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  domainOf,
  foundHosts,
  groupHead,
  offerTitle,
  offersPairing,
  pairedOf,
  pairingFor,
  serversEdited,
  hostList,
  lookedLines,
  pairedMail,
  serverSummary,
  syncLine,
  urlProblem,
  viaText,
  withPairs,
} from "../src/lib/dav.ts";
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

test("a paired account is headed and placed as its mail account", () => {
  const work = { id: 1, name: "Work", username: "w@example.test" };
  const personal = { id: 2, name: "Personal", username: "p@example.test" };
  const dav = { id: 5, name: "Calendars and contacts", username: "p@example.test", pairedWith: 2 };
  const alone = { id: 6, name: "Calendars and contacts", username: "x@example.test", pairedWith: null };
  const orphan = { id: 7, name: "Calendars and contacts", username: "y@example.test", pairedWith: 99 };
  const all = [dav, work, alone, personal, orphan];
  assert.equal(pairedMail(dav, all), personal);
  assert.equal(pairedMail(orphan, all), null);
  assert.deepEqual(groupHead(dav, all), { id: 2, name: "Personal", username: "p@example.test" });
  assert.deepEqual(groupHead(alone, all), { id: 6, name: "Calendars and contacts", username: "x@example.test" });
  assert.deepEqual(
    withPairs(all).map((a) => a.id),
    [1, 6, 2, 5, 7],
  );
});

test("the line under a group", () => {
  const s = (syncing, first, error) => ({ accountId: 5, syncing, first, error });
  assert.deepEqual(syncLine(s(true, true, null), "dav.example.test", "calendars"), {
    text: "Syncing calendars from dav.example.test…",
    error: false,
  });
  assert.equal(syncLine(s(true, false, null), "dav.example.test", "calendars"), null);
  assert.deepEqual(syncLine(s(false, false, "auth"), "dav.example.test", "contacts"), {
    text: "Can't sign in to dav.example.test",
    error: true,
  });
  assert.equal(syncLine(s(false, false, "network"), "dav.example.test", "contacts"), null);
  assert.equal(syncLine(undefined, "dav.example.test", "contacts"), null);
});

test("the pairing offer is for the user's own password mail accounts without calendars or contacts", () => {
  const imap = { id: 1, username: "Minh@Home.example.test", mail: true, calendar: false, contacts: false };
  assert.equal(offersPairing(imap), true);
  assert.equal(offersPairing({ ...imap, calendar: true }), false);
  assert.equal(offersPairing({ ...imap, calendar: undefined }), false);
  assert.equal(offersPairing({ ...imap, parentId: 7 }), false);
  assert.equal(offersPairing({ ...imap, signIn: "oauth" }), false);
  assert.equal(offersPairing({ ...imap, mail: false }), false);
  const dav = { id: 2, username: "minh@home.example.test", mail: false, dav: {} };
  assert.equal(pairingFor(" minh@home.example.test ", [dav, imap])?.id, 1);
  assert.equal(pairingFor("other@home.example.test", [dav, imap]), null);
  assert.equal(pairingFor("", [imap]), null);
});

test("the offer is titled by what was found, and edits of the servers are noticed", () => {
  assert.equal(offerTitle({ calHost: "a", cardHost: "b" }), "Calendars and contacts found");
  assert.equal(offerTitle({ calHost: "a", cardHost: null }), "Calendars found");
  assert.equal(offerTitle({ calHost: null, cardHost: "b" }), "Contacts found");
  assert.equal(pairedOf(1, [{ id: 2, pairedWith: 1 }])?.id, 2);
  assert.equal(pairedOf(3, [{ id: 2, pairedWith: 1 }]), null);
  const stored = { calendars: "https://a/cal/", contacts: null };
  assert.equal(serversEdited(stored, { calendars: " https://a/cal/ ", contacts: "" }), false);
  assert.equal(serversEdited(stored, { calendars: "https://a/cal2/", contacts: "" }), true);
});
