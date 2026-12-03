// Unit tests for the words of an OAuth sign-in (card ux-62). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  adminMail,
  bannerTitle,
  belongsHint,
  expiredReason,
  keychainLine,
  oauthProfile,
  oauthTip,
  personalService,
  pieces,
  problemView,
  providerOf,
  signInTitle,
  signsInWithOAuth,
} from "../src/lib/oauthSignIn.ts";

// Synthetic profiles: the code must say the same for any provider's names.
const ms = {
  providerName: "Microsoft",
  serviceName: "Microsoft 365 or Outlook.com",
  accountName: "work or school account",
  requirement: "",
  method: "oauth",
  helpUrl: "https://outlook.example.test/",
};
const other = { ...ms, providerName: "Example", serviceName: "Example Mail" };

test("only an OAuth profile opens the browser step", () => {
  assert.equal(oauthProfile(ms), ms);
  assert.equal(oauthProfile({ ...ms, method: "app_password" }), null);
  assert.equal(oauthProfile(null), null);
  assert.equal(signsInWithOAuth({ signIn: "oauth" }), true);
  assert.equal(signsInWithOAuth({ signIn: "server" }), false);
  assert.equal(signsInWithOAuth({}), false);
});

test("the words come from the profile's names", () => {
  assert.equal(signInTitle(ms), "Sign in with Microsoft");
  assert.equal(signInTitle(other), "Sign in with Example");
  assert.equal(belongsHint(ms), "Your address belongs to Microsoft 365 or Outlook.com.");
  assert.equal(oauthTip(other).title, "Example asks you to sign in on its own page");
  assert.match(keychainLine(other), /^What Example gives NoMailer/);
  assert.equal(providerOf(null), "your provider");
  assert.equal(personalService(ms), "Outlook.com");
  assert.equal(personalService(other), "Example Mail");
  assert.equal(bannerTitle("Contoso", ms), "Contoso needs you to sign in to Microsoft again.");
  assert.equal(bannerTitle("Contoso", null), "Contoso needs you to sign in again.");
  assert.equal(expiredReason(other), "Example needs you to sign in again.");
});

test("each problem maps to its view", () => {
  assert.deepEqual(problemView({ kind: "admin_approval", consentUrl: "https://x.example.test/" }, ms, true), {
    kind: "admin",
    consentUrl: "https://x.example.test/",
  });
  assert.deepEqual(problemView({ kind: "smtp_off" }, ms, true), { kind: "smtp_off", serverSays: null });
  assert.deepEqual(problemView({ kind: "timeout" }, ms, true), { kind: "timeout" });
  const cancelled = problemView({ kind: "cancelled", afterRequest: false }, ms, true);
  assert.equal(cancelled.kind === "error" && cancelled.error.text, "You closed Microsoft's page or chose not to allow NoMailer. Nothing was added.");
  const after = problemView({ kind: "cancelled", afterRequest: true }, ms, true);
  assert.equal(after.kind === "error" && after.error.text, "Try again once your admin has approved NoMailer.");
  const imap = problemView({ kind: "imap_off", personal: false, serverSays: "AUTHENTICATE failed." }, ms, true);
  assert.equal(imap.kind === "error" && imap.error.refused, true);
  const personal = problemView({ kind: "imap_off", personal: true }, ms, true);
  assert.equal(personal.kind === "error" && personal.error.title, "Turn on IMAP in Outlook.com");
  assert.equal(personal.kind === "error" && personal.error.openService, "Outlook.com");
  const net = problemView({ kind: "network" }, other, true);
  assert.equal(net.kind === "error" && net.error.title, "NoMailer couldn't reach Example.");
  const nc = problemView({ kind: "not_configured" }, ms, true);
  assert.equal(nc.kind === "error" && nc.error.primary, "none");
  const o = problemView({ kind: "other", message: "Boom." }, ms, false);
  assert.equal(o.kind === "error" && o.error.text, "Boom.");
});

test("a wrong account can be added only while adding", () => {
  const p = { kind: "wrong_account", signedInAs: "b@example.test", expected: "a@example.test" };
  const adding = problemView(p, ms, true);
  assert.equal(adding.kind === "error" && adding.error.primary, "use_signed_in");
  assert.equal(adding.kind === "error" && adding.error.primaryLabel, "Use b@example.test");
  const again = problemView(p, ms, false);
  assert.equal(again.kind === "error" && again.error.primary, "retry");
});

test("pieces sets the given words in bold", () => {
  assert.deepEqual(pieces("You signed in as b instead of a.", ["b", "a."]), [
    { text: "You signed in as " },
    { text: "b", strong: true },
    { text: " instead of " },
    { text: "a.", strong: true },
  ]);
  assert.deepEqual(pieces("plain"), [{ text: "plain" }]);
});

test("the admin mail has no recipient and the link in its body", () => {
  assert.equal(
    adminMail("https://login.example.test/consent?a=1&b=2"),
    "mailto:?subject=Please%20approve%20NoMailer&body=https%3A%2F%2Flogin.example.test%2Fconsent%3Fa%3D1%26b%3D2",
  );
});
