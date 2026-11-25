// Unit tests for the error banner and the unsaved-changes notice (ux-03; error kinds since ux-05); run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  errorKindOf,
  passwordFailure,
  passwordPage,
  passwordTarget,
  accountPage,
  accountPageTarget,
  signInNeeded,
  syncFailure,
  unsavedChanges,
  unsavedTitle,
} from "../src/lib/syncStatus.ts";
import { BridgeError, toBridgeError } from "../src/bridge/errors.ts";

const AUTH = "The server refused the username or password. Check them and try again.";
const draft = (over) => ({
  draftId: 7,
  subject: "Budget",
  to: [],
  sending: false,
  failed: false,
  attempts: 0,
  error: null,
  errorKind: null,
  ...over,
});
const change = (over) => ({ operationId: 3, action: "Move", subject: "Contract draft v3", error: "refused", errorKind: "server", ...over });

test("sign-in is needed when the kind says the credentials were refused, whatever the wording", () => {
  assert.equal(signInNeeded(null, [], []), false);
  assert.equal(signInNeeded({ kind: "auth", message: "anything" }, [], []), true);
  assert.equal(signInNeeded({ kind: "network", message: AUTH }, [], []), false);
  assert.equal(signInNeeded(null, [draft({ attempts: 2, error: "x", errorKind: "auth" })], []), true);
  assert.equal(signInNeeded(null, [], [change({ errorKind: "auth" })]), true);
  assert.equal(signInNeeded({ kind: "other", message: "x" }, [draft({ error: AUTH, errorKind: "other" })], [change({})]), false);
});

test("a failed sync keeps the kind of a bridge error and is other for anything else", () => {
  assert.deepEqual(syncFailure(new BridgeError("No password", "auth")), { kind: "auth", message: "No password" });
  assert.deepEqual(syncFailure(new Error("boom")), { kind: "other", message: "boom" });
  assert.deepEqual(syncFailure("plain"), { kind: "other", message: "plain" });
  assert.equal(errorKindOf({ kind: "server" }), "server");
  assert.equal(errorKindOf({ kind: "bogus" }), "other");
  assert.equal(errorKindOf(null), "other");
});

test("what a shell rejects with becomes an Error, with the kind when it has one", () => {
  const typed = toBridgeError({ kind: "network", message: "Could not reach the server." });
  assert.ok(typed instanceof BridgeError);
  assert.equal(typed.kind, "network");
  assert.equal(typed.message, "Could not reach the server.");
  assert.equal(toBridgeError({ kind: "weird", message: "m" }).kind, "other");
  const text = toBridgeError("The draft no longer exists.");
  assert.ok(!(text instanceof BridgeError));
  assert.equal(text.message, "The draft no longer exists.");
  const error = new Error("kept");
  assert.equal(toBridgeError(error), error);
});

test("the banner's page opens one account's password field", () => {
  assert.equal(passwordPage(12), "password-12");
  assert.equal(passwordTarget("password-12"), 12);
  assert.equal(passwordTarget("accounts"), null);
  assert.equal(passwordTarget("password-"), null);
  assert.equal(passwordTarget("password-1x"), null);
  assert.equal(passwordTarget("../password-1"), null);
});

test("a refused new password is worded for the field; other failures keep their text", () => {
  assert.match(passwordFailure(new BridgeError(AUTH, "auth")), /did not accept this password/);
  assert.equal(passwordFailure(new BridgeError("IMAP server: Could not reach the server (x).", "network")), "IMAP server: Could not reach the server (x).");
  assert.equal(passwordFailure(new Error("Enter the new password.")), "Enter the new password.");
});

test("refused changes and failed drafts offer Retry and Discard", () => {
  const items = unsavedChanges(
    [change({})],
    [draft({}), draft({ draftId: 8, subject: "", sending: true, failed: true }), draft({ draftId: 9, failed: true })],
  );
  assert.equal(items.length, 3);
  assert.deepEqual(items[0], {
    key: "change-3",
    text: "Move: “Contract draft v3”. The server refused the change, so it was undone.",
    retry: { kind: "change", operationId: 3 },
    discard: { kind: "change", operationId: 3 },
  });
  assert.equal(items[1].text, "“(no subject)” was not sent. It is kept in the Outbox.");
  assert.deepEqual(items[1].retry, { kind: "draft", draftId: 8 });
  assert.deepEqual(items[2].discard, { kind: "draft", draftId: 9 });
  assert.match(items[2].text, /^The draft “Budget” was not saved/);
});

test("with several accounts each refused change names its account and is retried on it", () => {
  const names = { 1: "Work", 4: "Harbor Shop" };
  const items = unsavedChanges(
    [{ ...change({}), accountId: 4 }],
    [{ ...draft({ failed: true }), accountId: 1 }],
    (id) => names[id] ?? null,
  );
  assert.equal(items[0].text, "Harbor Shop: Move: “Contract draft v3”. The server refused the change, so it was undone.");
  assert.deepEqual(items[0].retry, { kind: "change", operationId: 3, accountId: 4 });
  assert.deepEqual(items[0].discard, { kind: "change", operationId: 3, accountId: 4 });
  assert.match(items[1].text, /^Work: The draft “Budget” was not saved/);
  // One account: no name, as before.
  assert.equal(unsavedChanges([{ ...change({}), accountId: 4 }], [], () => null)[0].text, "Move: “Contract draft v3”. The server refused the change, so it was undone.");
});

test("a mail page of Settings can name the account it opens on", () => {
  assert.equal(accountPage("rules", 3), "rules-3");
  assert.equal(accountPage("auto-replies", 41), "auto-replies-41");
  assert.deepEqual(accountPageTarget("rules-3"), { page: "rules", accountId: 3 });
  assert.deepEqual(accountPageTarget("auto-replies-41"), { page: "auto-replies", accountId: 41 });
  assert.equal(accountPageTarget("rules"), null);
  assert.equal(accountPageTarget("rules-"), null);
  assert.equal(accountPageTarget("rules-1x"), null);
  assert.equal(accountPageTarget("about-1"), null);
  assert.equal(accountPageTarget("password-1"), null);
});

test("the notice title counts the changes", () => {
  assert.equal(unsavedTitle(1), "1 change could not be saved");
  assert.equal(unsavedTitle(4), "4 changes could not be saved");
});
