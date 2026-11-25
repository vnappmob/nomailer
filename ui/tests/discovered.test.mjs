// Unit tests for the "Mail server found" table of Add account. Run with
// `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { foundRows, kindOf, serversOf } from "../src/lib/discovered.ts";

const jmap = {
  sessionUrl: "https://mail.example.test/.well-known/jmap",
  host: "mail.example.test",
  via: "a DNS SRV record of your email domain",
  protocol: "jmap",
  servers: [{ role: "jmap", host: "mail.example.test", port: 443, security: "https" }],
};

const imap = {
  sessionUrl: "imaps://imap.example.test:993?smtp=smtp.example.test:587",
  host: "imap.example.test",
  via: "DNS SRV records of your email domain (IMAP and SMTP)",
  protocol: "imap",
  servers: [
    { role: "imap", host: "imap.example.test", port: 993, security: "tls" },
    { role: "smtp", host: "smtp.example.test", port: 587, security: "starttls" },
  ],
};

const rows = (found) => Object.fromEntries(foundRows(found).map((r) => [r.label, r.lines]));

test("a JMAP server shows its address, how it was found and HTTPS", () => {
  assert.deepEqual(rows(jmap), {
    Server: ["https://mail.example.test"],
    "Found through": ["A DNS SRV record of your email domain"],
    Connection: ["Encrypted (HTTPS)"],
  });
  assert.equal(kindOf(jmap), "JMAP");
  assert.deepEqual(
    foundRows(jmap).map((r) => r.label),
    ["Server", "Found through", "Connection"],
  );
});

test("a JMAP server on another port shows the port", () => {
  const found = { ...jmap, servers: [{ ...jmap.servers[0], port: 8443 }] };
  assert.deepEqual(rows(found).Server, ["https://mail.example.test:8443"]);
});

test("the web shell's result is read from the session address", () => {
  const web = { sessionUrl: "https://mail.example.test/jmap/session", host: "mail.example.test", via: "the server this page is served from" };
  assert.deepEqual(serversOf(web), [{ role: "jmap", host: "mail.example.test", port: 443, security: "https" }]);
  assert.deepEqual(rows(web).Connection, ["Encrypted (HTTPS)"]);
  assert.deepEqual(rows(web)["Found through"], ["The server this page is served from"]);
});

test("IMAP and SMTP name both servers and each encryption", () => {
  assert.deepEqual(rows(imap), {
    Server: ["Incoming (IMAP): imap.example.test:993", "Outgoing (SMTP): smtp.example.test:587"],
    "Found through": ["DNS SRV records of your email domain (IMAP and SMTP)"],
    Connection: ["Encrypted: TLS (IMAP), STARTTLS (SMTP)"],
  });
  assert.equal(kindOf(imap), "IMAP + SMTP");
});

test("one encryption for both servers is said once", () => {
  const tls = { ...imap, servers: imap.servers.map((s) => ({ ...s, port: s.role === "smtp" ? 465 : 993, security: "tls" })) };
  assert.deepEqual(rows(tls).Connection, ["Encrypted (TLS)"]);
});

test("POP3 and SMTP read like IMAP", () => {
  const pop3 = {
    ...imap,
    protocol: "pop3",
    servers: [
      { role: "pop3", host: "pop.example.test", port: 995, security: "tls" },
      { role: "smtp", host: "smtp.example.test", port: 465, security: "tls" },
    ],
  };
  assert.deepEqual(rows(pop3).Server, ["Incoming (POP3): pop.example.test:995", "Outgoing (SMTP): smtp.example.test:465"]);
  assert.deepEqual(rows(pop3).Connection, ["Encrypted (TLS)"]);
  assert.equal(kindOf(pop3), "POP3 + SMTP");
});

test("a result without servers falls back to the host", () => {
  const odd = { sessionUrl: "not a url", host: "mail.example.test", via: "x" };
  assert.deepEqual(rows(odd).Server, ["mail.example.test"]);
  assert.deepEqual(rows(odd).Connection, ["Encrypted"]);
});

test("settings from an autoconfig file say so under Found through", () => {
  const rows = foundRows({
    sessionUrl: "imaps://imap.example.test:993/?smtp=submissions://smtp.example.test:465&address=someone%40example.test",
    host: "imap.example.test",
    via: "your email domain's autoconfig file",
    protocol: "imap",
    username: "someone",
    servers: [
      { role: "imap", host: "imap.example.test", port: 993, security: "tls" },
      { role: "smtp", host: "smtp.example.test", port: 465, security: "tls" },
    ],
  });
  assert.deepEqual(rows[1], { label: "Found through", lines: ["Your email domain's autoconfig file"] });
  assert.deepEqual(rows[2].lines, ["Encrypted (TLS)"]);
});
