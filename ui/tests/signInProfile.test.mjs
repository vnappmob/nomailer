// Unit tests for the words of a sign-in profile and the "Server says" text
// (card p5-12). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addHint,
  addRefused,
  addTip,
  appPassword,
  isHttps,
  linkParts,
  passwordLabel,
  savedHelp,
  savedRefused,
} from "../src/lib/signInProfile.ts";
import { BridgeError, toBridgeError } from "../src/bridge/errors.ts";

// Synthetic profiles: the code must say the same for any provider's names.
const google = {
  providerName: "Google",
  serviceName: "Gmail",
  accountName: "Google Account",
  requirement: "2-Step Verification",
  passwordKind: "app_password",
  helpUrl: "https://support.google.com/accounts/answer/185833",
};
const other = { ...google, providerName: "Example", serviceName: "Example Mail", accountName: "Example ID", requirement: "a second factor" };

test("only an app password profile changes the field", () => {
  assert.equal(appPassword(google), google);
  assert.equal(appPassword(null), null);
  assert.equal(appPassword(undefined), null);
  assert.equal(appPassword({ ...google, passwordKind: "other" }), null);
  assert.equal(passwordLabel(google), "App password");
  assert.equal(passwordLabel(null), "Password");
});

test("the sentences of the approved mockups come from the profile's names", () => {
  assert.equal(addHint(google), "Paste the code Google shows you.");
  assert.deepEqual(addTip(google), {
    title: "Google needs an app password",
    text: "Your Google Account password won't work here. Creating an app password needs 2-Step Verification.",
  });
  assert.deepEqual(addRefused(google), {
    title: "Google didn't accept this password",
    text: "Gmail needs an app password here, not your Google Account password. Create one, paste it above, then Connect again.",
  });
  assert.equal(savedRefused(google).title, "Google refused the saved app password");
  assert.match(savedRefused(google).text, /change your Google Account password or remove the app password in your Google Account\./);
  assert.equal(savedHelp(google), "Kept in the system keychain. Google needs an app password, not your account password.");
  // Another provider gets the same sentences with its own names.
  assert.equal(addRefused(other).title, "Example didn't accept this password");
  assert.match(addTip(other).text, /Example ID password .* needs a second factor\.$/);
});

test("only https addresses in a server's text become links", () => {
  assert.deepEqual(linkParts("Application-specific password required: https://example.test/help (Failure)"), [
    { text: "Application-specific password required: " },
    { text: "https://example.test/help", url: "https://example.test/help" },
    { text: " (Failure)" },
  ]);
  assert.deepEqual(linkParts("see https://example.test/a?p=1."), [
    { text: "see " },
    { text: "https://example.test/a?p=1", url: "https://example.test/a?p=1" },
    { text: "." },
  ]);
  for (const text of ["go to http://example.test/x", "javascript:alert(1)", "file:///etc/passwd", "plain text"]) {
    assert.deepEqual(linkParts(text), [{ text }], text);
  }
  assert.deepEqual(linkParts(""), []);
  assert.equal(isHttps("https://example.test/"), true);
  assert.equal(isHttps("http://example.test/"), false);
  assert.equal(isHttps("https://"), false);
});

test("a failure from the shell keeps the server that refused and what it said", () => {
  const e = toBridgeError({ kind: "auth", message: "IMAP server: refused", server: "incoming", serverSays: "Try again" });
  assert.ok(e instanceof BridgeError);
  assert.equal(e.kind, "auth");
  assert.equal(e.server, "incoming");
  assert.equal(e.serverSays, "Try again");
  const plain = toBridgeError({ kind: "auth", message: "refused", server: "elsewhere", serverSays: "" });
  assert.equal(plain.server, undefined);
  assert.equal(plain.serverSays, undefined);
});
