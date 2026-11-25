// Unit tests for the manual IMAP and SMTP fields of the account form. Run
// with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { emptyServers, guessedFields, guessHosts, portFor, problem } from "../src/lib/imapForm.ts";

test("default ports follow the security choice, typed ports stay", () => {
  assert.equal(portFor("imap", "starttls", 993), 143);
  assert.equal(portFor("imap", "tls", 143), 993);
  assert.equal(portFor("smtp", "starttls", 465), 587);
  assert.equal(portFor("smtp", "tls", 2525), 2525);
});

test("hosts are guessed from the email domain only when it looks like one", () => {
  assert.deepEqual(guessHosts("User@Example.test"), {
    imap: "imap.example.test",
    smtp: "smtp.example.test",
  });
  assert.equal(guessHosts("no-domain"), null);
  assert.equal(guessHosts("a@localhost"), null);
});

test("fields are checked before anything is sent", () => {
  const s = emptyServers();
  assert.match(problem(s), /IMAP/);
  s.imapHost = "imap.example.test";
  assert.match(problem(s), /SMTP/);
  s.smtpHost = "smtp.example.test";
  assert.equal(problem(s), null);
  s.smtpPort = 0;
  assert.match(problem(s), /Ports/);
  s.smtpPort = 587;
  s.imapHost = "imap example";
  assert.match(problem(s), /IMAP/);
});

test("guessed host names are marked until the user changes them", () => {
  const guess = guessHosts("someone@Example.test");
  assert.deepEqual(guessedFields({ imapHost: "imap.example.test", smtpHost: "smtp.example.test" }, guess), {
    imap: true,
    smtp: true,
  });
  assert.deepEqual(guessedFields({ imapHost: "mail.example.test", smtpHost: "smtp.example.test" }, guess), {
    imap: false,
    smtp: true,
  });
  assert.deepEqual(guessedFields({ imapHost: "imap.example.test", smtpHost: "" }, null), {
    imap: false,
    smtp: false,
  });
});
