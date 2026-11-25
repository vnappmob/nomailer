// Unit tests for the manual POP3 and SMTP fields of the account form. Run
// with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { emptyPop3Servers, guessHosts, portFor, problem } from "../src/lib/pop3Form.ts";

test("a new account leaves messages on the server and uses implicit TLS", () => {
  const s = emptyPop3Servers();
  assert.equal(s.leaveOnServer, true);
  assert.equal(s.leaveDays, 0);
  assert.equal(s.popSecurity, "tls");
  assert.equal(s.popPort, 995);
});

test("default ports follow the security choice, typed ports stay", () => {
  assert.equal(portFor("pop", "starttls", 995), 110);
  assert.equal(portFor("pop", "tls", 110), 995);
  assert.equal(portFor("smtp", "starttls", 465), 587);
  assert.equal(portFor("pop", "tls", 1995), 1995);
});

test("hosts are guessed from the email domain only when it looks like one", () => {
  assert.deepEqual(guessHosts("User@Example.test"), {
    pop: "pop.example.test",
    smtp: "smtp.example.test",
  });
  assert.equal(guessHosts("no-domain"), null);
});

test("fields are checked before anything is sent", () => {
  const s = emptyPop3Servers();
  assert.match(problem(s), /POP3/);
  s.popHost = "pop.example.test";
  assert.match(problem(s), /SMTP/);
  s.smtpHost = "smtp.example.test";
  assert.equal(problem(s), null);
  s.popPort = 0;
  assert.match(problem(s), /Ports/);
  s.popPort = 995;
  s.leaveDays = -1;
  assert.match(problem(s), /days/);
  s.leaveOnServer = false;
  assert.equal(problem(s), null);
});
