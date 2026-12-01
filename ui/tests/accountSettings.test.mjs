// Unit tests for "Change account settings…" (card ux-41, D51, slice 1): the
// "Was …" hints, the form after a change of server type, when Save may be
// offered, and the wording of a test's result. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  capabilityLines,
  failureWord,
  fieldsAt,
  portFor,
  problem,
  resultTitle,
  serverLabel,
  serverLine,
  serverWas,
  testedKey,
  textWas,
  unchanged,
  verdictText,
  withKind,
  keptLines,
  downloadedLines,
  switchWarnings,
  messages,
} from "../src/lib/accountSettings.ts";

const imap = {
  kind: "imap",
  server: "",
  username: "minh@home.example.test",
  email: "minh@home.example.test",
  incoming: { host: "imap.home.example.test", port: 993, security: "tls" },
  outgoing: { host: "smtp.home.example.test", port: 465, security: "tls" },
  leaveOnServer: false,
  leaveDays: 0,
};

const jmap = {
  kind: "jmap",
  server: "https://mail.example.test/jmap/session",
  username: "minh.tran@example.test",
  email: "",
  incoming: null,
  outgoing: null,
  leaveOnServer: false,
  leaveDays: 0,
};

const ok = (role, protocol, host, port, security) => ({
  role,
  protocol,
  host,
  port,
  security,
  signedIn: true,
  kind: null,
  message: null,
});
const bad = (role, protocol, host, port, security, kind) => ({
  ...ok(role, protocol, host, port, security),
  signedIn: false,
  kind,
  message: "Why.",
});

test("a changed host shows the old host; a changed port or security the whole server", () => {
  const moved = { ...imap.incoming, host: "mail.example.test" };
  assert.equal(serverWas(imap.incoming, moved), "Was imap.home.example.test");
  assert.equal(serverWas(imap.incoming, { ...imap.incoming }), null);
  // Case is not a change of host.
  assert.equal(
    serverWas(imap.incoming, {
      ...imap.incoming,
      host: "IMAP.home.example.test",
    }),
    null,
  );
  assert.equal(
    serverWas(imap.outgoing, {
      host: "smtp.home.example.test",
      port: 587,
      security: "starttls",
    }),
    "Was smtp.home.example.test:465 · SSL/TLS",
  );
  assert.equal(
    textWas(
      "https://mail.example.test/jmap/session",
      "https://jmap.example.test",
    ),
    "Was https://mail.example.test/jmap/session",
  );
  assert.equal(textWas("a@example.test", " a@example.test "), null);
  assert.equal(textWas("", "new"), null);
});

test("ports follow the security choice unless typed", () => {
  assert.equal(portFor("imap", "starttls", 993), 143);
  assert.equal(portFor("smtp", "starttls", 465), 587);
  assert.equal(portFor("pop3", "tls", 110), 995);
  assert.equal(portFor("smtp", "starttls", 2525), 2525);
});

test("changing the server type gives the new type's fields and back the stored ones", () => {
  const toJmap = withKind(imap, imap, "jmap");
  assert.equal(toJmap.kind, "jmap");
  assert.equal(toJmap.incoming, null);
  assert.equal(toJmap.server, "");
  assert.equal(toJmap.username, "minh@home.example.test");
  const back = withKind(toJmap, imap, "imap");
  assert.deepEqual(back, imap);
  const toImap = withKind(jmap, jmap, "imap");
  assert.equal(toImap.email, "minh.tran@example.test");
  assert.deepEqual(toImap.incoming, { host: "", port: 993, security: "tls" });
  assert.deepEqual(toImap.outgoing, { host: "", port: 465, security: "tls" });
});

test("the form says what to correct before a test", () => {
  assert.equal(problem(imap), null);
  assert.equal(
    problem({ ...imap, incoming: { ...imap.incoming, host: "imap example" } }),
    "Enter the IMAP server's host name.",
  );
  assert.equal(
    problem({
      ...imap,
      kind: "pop3",
      incoming: { ...imap.incoming, host: "" },
    }),
    "Enter the POP3 server's host name.",
  );
  assert.equal(
    problem({ ...imap, outgoing: { ...imap.outgoing, port: 0 } }),
    "Ports are numbers from 1 to 65535.",
  );
  assert.equal(
    problem({ ...imap, email: "nobody" }),
    "Enter the sending address, for example name@example.test.",
  );
  assert.equal(problem(jmap), null);
  assert.equal(
    problem({ ...jmap, server: "mail.example.test" }),
    "Enter an address that starts with https://.",
  );
  assert.equal(problem({ ...jmap, username: " " }), "Enter the user name.");
});

test("Save follows exactly the values that were tested", () => {
  const tested = testedKey(imap, "");
  assert.equal(testedKey(structuredClone(imap), ""), tested);
  // Whitespace and the case of a host are not changes.
  assert.equal(
    testedKey(
      {
        ...imap,
        username: ` ${imap.username} `,
        incoming: { ...imap.incoming, host: "IMAP.home.example.test" },
      },
      "",
    ),
    tested,
  );
  assert.notEqual(
    testedKey({ ...imap, incoming: { ...imap.incoming, port: 143 } }, ""),
    tested,
  );
  // A typed password is part of what was tested.
  assert.notEqual(testedKey(imap, "secret"), tested);
  // Leave on server matters for POP3 only.
  assert.equal(testedKey({ ...imap, leaveOnServer: true }, ""), tested);
  assert.ok(unchanged(imap, structuredClone(imap)));
  assert.ok(!unchanged(imap, { ...imap, email: "other@example.test" }));
});

test("the result names the server that failed and marks its fields", () => {
  const passed = {
    servers: [
      ok("incoming", "IMAP", "mail.example.test", 993, "tls"),
      ok("outgoing", "SMTP", "mail.example.test", 465, "tls"),
    ],
    verdict: "same",
    movedBecause: null,
    gained: [],
    lost: [],
    passed: true,
  };
  assert.equal(resultTitle(passed), "Signed in to both servers");
  const smtp = bad(
    "outgoing",
    "SMTP",
    "smtp.mail.example.test",
    587,
    "starttls",
    "auth",
  );
  const failed = {
    ...passed,
    servers: [passed.servers[0], smtp],
    verdict: null,
    passed: false,
  };
  assert.equal(resultTitle(failed), "Couldn't sign in to the SMTP server");
  assert.equal(
    resultTitle({
      ...failed,
      servers: [bad("incoming", "IMAP", "h", 1, "tls", "network"), smtp],
    }),
    "Couldn't sign in to either server",
  );
  assert.equal(
    resultTitle({
      ...passed,
      servers: [ok("server", "JMAP", "jmap.example.test", 443, "https")],
    }),
    "Signed in to the server",
  );
  assert.deepEqual(fieldsAt(smtp), ["password"]);
  assert.deepEqual(
    fieldsAt(bad("incoming", "IMAP", "h", 143, "starttls", "tls")),
    ["incoming.security", "incoming.port"],
  );
  assert.deepEqual(
    fieldsAt(bad("outgoing", "SMTP", "h", 25, "tls", "network")),
    ["outgoing.host", "outgoing.port"],
  );
  assert.deepEqual(
    fieldsAt(bad("server", "JMAP", "h", 443, "https", "network")),
    ["server"],
  );
  assert.deepEqual(fieldsAt(passed.servers[0]), []);
  assert.equal(failureWord(smtp), "Refused");
  assert.equal(
    failureWord(bad("incoming", "IMAP", "h", 143, "starttls", "tls")),
    "Not secured",
  );
  assert.equal(serverLabel(smtp), "Outgoing (SMTP)");
  assert.equal(
    serverLabel({ role: "server", protocol: "JMAP" }),
    "Server (JMAP)",
  );
  assert.equal(serverLine(smtp), "smtp.mail.example.test:587 · STARTTLS");
  assert.equal(
    serverLine(ok("server", "JMAP", "jmap.example.test", 443, "https")),
    "jmap.example.test",
  );
  assert.equal(
    serverLine(ok("server", "JMAP", "jmap.example.test", 8443, "https")),
    "jmap.example.test:8443",
  );
});

test("the verdict says what Save does", () => {
  const r = {
    servers: [],
    verdict: "same",
    movedBecause: null,
    gained: [],
    lost: [],
    passed: true,
  };
  assert.deepEqual(verdictText(r, "imap", "imap"), {
    title: "Same mailbox.",
    text: "NoMailer reconnects; nothing is downloaded again.",
  });
  assert.equal(
    verdictText(
      { ...r, verdict: "moved", movedBecause: "missing" },
      "imap",
      "imap",
    ).title,
    "This is a different mailbox.",
  );
  assert.match(
    verdictText(
      { ...r, verdict: "moved", movedBecause: "missing" },
      "imap",
      "imap",
    ).text,
    /^Save shows what is kept and downloads/,
  );
  assert.equal(
    verdictText({ ...r, verdict: "moved", movedBecause: "protocol" }, "imap", "jmap").title,
    "Changing from IMAP to JMAP.",
  );
  assert.equal(
    verdictText({ ...r, verdict: "moved", movedBecause: "missing", restartDownloads: true }, "pop3", "pop3").title,
    "This is a different POP3 mailbox.",
  );
  assert.equal(verdictText({ ...r, verdict: null }, "imap", "imap"), null);
  assert.deepEqual(
    capabilityLines({
      ...r,
      gained: ["Calendars", "Contacts"],
      lost: ["Send later on the server"],
    }),
    [
      "The new server also offers Calendars and Contacts.",
      "The new server doesn't offer Send later on the server.",
    ],
  );
  assert.deepEqual(capabilityLines(r), []);
});

// ---- Repair (slice 2) ----

import { addressDomain, repairValue, repairVerdict, visibleRows } from "../src/lib/accountSettings.ts";

const report = (outcome) => ({
  address: "pilot@example.test",
  servers: [],
  signedIn: true,
  found: null,
  tried: [],
  outcome,
  rows: [],
});

test("repair: the domain and the shown values", () => {
  assert.equal(addressDomain("pilot@example.test"), "example.test");
  assert.equal(repairValue("993 · tls"), "993 · SSL/TLS");
  assert.equal(repairValue("587 · starttls"), "587 · STARTTLS");
  assert.equal(repairValue("443 · https"), "443 · HTTPS");
  assert.equal(repairValue("imap.example.test"), "imap.example.test");
});

test("repair: the verdict and its button by outcome", () => {
  assert.deepEqual(
    [repairVerdict(report("match")).title, repairVerdict(report("match")).action],
    ["Your settings match what example.test publishes.", null],
  );
  assert.equal(repairVerdict(report("differs")).title, "example.test publishes different settings.");
  assert.equal(repairVerdict(report("differs")).action, "Use these settings");
  assert.equal(repairVerdict(report("jmap")).title, "example.test now offers a JMAP server.");
  assert.equal(repairVerdict(report("jmap")).action, "Switch to JMAP…");
  assert.equal(repairVerdict(report("none")).title, "example.test publishes no settings.");
  assert.equal(repairVerdict(report("none")).action, null);
});

test("repair: a row empty on both sides is left out", () => {
  const dash = "—";
  const rows = [
    { key: "kind", current: "JMAP", found: "JMAP", differs: false },
    { key: "outgoing", current: dash, found: dash, differs: false },
    { key: "outgoingSecurity", current: dash, found: "587 · starttls", differs: true },
  ];
  assert.deepEqual(visibleRows(rows).map((r) => r.key), ["kind", "outgoingSecurity"]);
});

test("the confirmation of a switch names what is kept, downloaded and at risk (slices 3 to 5)", () => {
  const r = {
    servers: [],
    verdict: "moved",
    movedBecause: "protocol",
    gained: ["Calendars"],
    lost: [],
    passed: true,
    pending: { kept: [], held: [], notMade: [], heldSends: 2, unconfirmedSends: 1 },
    localMail: { count: 4212, bytes: 10, fromDownloads: true },
    storedBytes: 2048,
    restartDownloads: false,
  };
  assert.equal(messages(1), "1 message");
  assert.equal(messages(4212), "4,212 messages");
  assert.ok(keptLines(r).includes('The 4,212 messages on this computer, as folders under "On this computer"'));
  assert.ok(
    keptLines({ ...r, localMail: { ...r.localMail, fromDownloads: false } }).includes(
      'The 4,212 messages in "On this computer"',
    ),
  );
  assert.equal(keptLines({ ...r, localMail: null }).length, 2);
  const down = downloadedLines(r, (n) => `${n} B`);
  assert.match(down[0], /\(2048 B stored now\)/);
  assert.equal(down[1], "Calendars and contacts, when the new server offers them");
  const warnings = switchWarnings(r);
  assert.match(warnings[0], /^2 messages wait on the old server/);
  assert.match(warnings[1], /^One message may have been sent by the old server/);
  assert.match(warnings.at(-1), /not copied/);
  assert.equal(switchWarnings({ ...r, pending: null }).length, 1);
});
