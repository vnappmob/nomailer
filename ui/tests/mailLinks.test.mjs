// Unit tests for the links of message bodies (card ux-101): the window's
// list, the hover chip and the warning's lines. Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  chipText,
  hostParts,
  linkByHref,
  linkById,
  mailtoAddress,
  reasonLines,
  showLinks,
  warningId,
} from "../src/lib/mailLinks.ts";

const ID = "0123456789abcdef";
const suspicious = {
  href: `https://nomailer-link.invalid/${ID}`,
  url: "https://login.harbor-billing.example.net/session?next=%2Fpay",
  host: "login.harbor-billing.example.net",
  asciiHost: "login.harbor-billing.example.net",
  registrable: "example.net",
  shownHost: "billing.harbor.example.com",
  reasons: ["mismatch"],
};
const plain = {
  href: "https://docs.example.com/slides",
  url: "https://docs.example.com/slides",
  host: "docs.example.com",
  asciiHost: "docs.example.com",
  registrable: "example.com",
  reasons: [],
};

test("stand-in ids are read only in the exact form the core writes", () => {
  assert.equal(warningId(`https://nomailer-link.invalid/${ID}`), ID);
  for (const other of [
    `https://nomailer-link.invalid/${ID.toUpperCase()}`,
    `https://nomailer-link.invalid/${ID}?x`,
    `http://nomailer-link.invalid/${ID}`,
    `https://nomailer-link.invalid.example.com/${ID}`,
    "https://example.com/",
  ]) {
    assert.equal(warningId(other), null, other);
  }
});

test("only links of shown messages are found, until the message goes", () => {
  assert.equal(linkById(ID), null);
  const stopA = showLinks([suspicious, plain]);
  const stopB = showLinks([suspicious]);
  assert.equal(linkById(ID)?.url, suspicious.url);
  assert.equal(linkById("ffffffffffffffff"), null);
  // A plain link is never asked about, even under a forged id.
  assert.equal(linkByHref(plain.href)?.url, plain.url);
  stopA();
  assert.equal(linkById(ID)?.url, suspicious.url, "still listed by the second message");
  assert.equal(linkByHref(plain.href), null);
  stopB();
  assert.equal(linkById(ID), null);
});

test("the registrable domain is set apart, an IP address is all bold", () => {
  assert.deepEqual(hostParts(suspicious), { sub: "login.harbor-billing.", reg: "example.net" });
  assert.deepEqual(hostParts({ host: "203.0.113.7" }), { sub: "", reg: "203.0.113.7" });
  assert.deepEqual(hostParts({ host: "notexample.net", registrable: "example.net" }), { sub: "", reg: "notexample.net" });
});

test("the chip shows the real address, the pill for a suspicious link", () => {
  const stop = showLinks([suspicious, plain]);
  const sus = chipText(suspicious.href);
  assert.equal(sus.suspicious, true);
  assert.equal(sus.before, "https://");
  assert.deepEqual(sus.host, { sub: "login.harbor-billing.", reg: "example.net" });
  assert.equal(sus.after, "/session?next=%2Fpay");
  assert.equal(chipText(plain.href).suspicious, false);
  stop();
  assert.equal(chipText(suspicious.href), null, "an unknown stand-in says nothing");
  assert.deepEqual(chipText("https://example.org/x"), { before: "https://example.org/x", host: null, after: "", suspicious: false });
  assert.equal(chipText("mailto:lan.nguyen@example.com?subject=Hi").before, "Email lan.nguyen@example.com");
  assert.equal(chipText("#top"), null);
  assert.equal(mailtoAddress("mailto:a%40b@example.com"), "a@b@example.com");
});

test("the chip shows a punycode host decoded", () => {
  const link = {
    href: `https://nomailer-link.invalid/${"a".repeat(16)}`,
    url: "https://track.xn--hrbor-supplies-vtl.test/parcel",
    host: "track.hаrbor-supplies.test",
    asciiHost: "track.xn--hrbor-supplies-vtl.test",
    registrable: "hаrbor-supplies.test",
    reasons: ["punycode"],
  };
  const stop = showLinks([link]);
  const chip = chipText(link.href);
  assert.equal(`${chip.before}${chip.host.sub}${chip.host.reg}${chip.after}`, "https://track.hаrbor-supplies.test/parcel");
  stop();
});

test("the warning lists one line per reason in the fixed order, with the exact text", () => {
  const all = {
    ...suspicious,
    host: "203.0.113.7",
    userinfo: "billing.harbor.example.com",
    reasons: ["junk", "numeric", "mismatch", "userinfo"],
  };
  assert.deepEqual(reasonLines(all), [
    "The address begins with “billing.harbor.example.com@”. Browsers ignore everything before the @, so the link really opens 203.0.113.7.",
    "The link text shows billing.harbor.example.com, but the link opens a different site.",
    "The link opens a numeric address instead of a named site. Companies rarely send links like this.",
    "This message is in Junk Email.",
  ]);
  assert.deepEqual(reasonLines({ ...plain, reasons: ["punycode"] }), [
    "The address uses letters from another alphabet that look like ordinary letters, so it can imitate a site you know.",
  ]);
});
