// Unit tests for accounts without calendars or address books (card ux-80).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  blockLabel,
  createLabel,
  creatingText,
  defaultName,
  emptyBlock,
  nextColour,
  refusedText,
} from "../src/lib/davEmpty.ts";

const HOST = "dav.example.test";
const at = new Date(2026, 10, 18, 10, 38).getTime();
const base = { host: HOST, refused: [], locale: "en-GB" };
const refused = { operationId: 7, kind: "calendar", name: "Calendar", reason: "the server does not allow it" };

test("an account that can create gets the empty state with Create", () => {
  const b = emptyBlock({ ...base, kind: "calendar", state: undefined, canCreate: true });
  assert.deepEqual(b, {
    tone: "plain",
    text: `No calendars on ${HOST} yet.`,
    actions: [{ action: "create", label: "Create a calendar…" }],
    refused: [],
  });
  const c = emptyBlock({ ...base, kind: "contacts", state: undefined, canCreate: true });
  assert.equal(c?.text, `No address books on ${HOST} yet.`);
  assert.equal(c?.actions[0]?.label, "Create an address book…");
});

test("an account that cannot create keeps the faint line", () => {
  assert.equal(emptyBlock({ ...base, kind: "calendar", state: undefined, canCreate: false }), null);
  assert.equal(emptyBlock({ ...base, host: null, kind: "calendar", state: undefined, canCreate: true }), null);
});

test("refused creates of the kind are listed, others are not", () => {
  const b = emptyBlock({ ...base, kind: "calendar", state: undefined, canCreate: false, refused: [refused] });
  assert.equal(b?.refused.length, 1);
  assert.deepEqual(b?.actions, []);
  assert.equal(emptyBlock({ ...base, kind: "contacts", state: undefined, canCreate: false, refused: [refused] }), null);
  assert.equal(refusedText(refused), "Couldn't create Calendar: the server does not allow it.");
  assert.equal(refusedText({ ...refused, reason: "" }), "Couldn't create Calendar.");
});

test("first-sync errors replace the empty state", () => {
  const state = (error) => ({ accountId: 1, syncing: false, first: true, error, checkedAt: at });
  const auth = emptyBlock({ ...base, kind: "calendar", state: state("auth"), canCreate: true });
  assert.equal(auth?.tone, "error");
  assert.equal(auth?.text, `Can't sign in to ${HOST}. The server refused the password.`);
  assert.deepEqual(auth?.actions.map((a) => a.action), ["password"]);
  const net = emptyBlock({ ...base, kind: "calendar", state: state("network"), canCreate: false });
  assert.equal(net?.text, `Can't connect to ${HOST}. Checked 10:38.`);
  assert.deepEqual(net?.actions.map((a) => a.action), ["retry", "server"]);
  const other = emptyBlock({ ...base, kind: "contacts", state: state("other"), canCreate: true });
  assert.equal(other?.text, `${HOST} answered with an error. Checked 10:38.`);
  assert.deepEqual(other?.actions.map((a) => a.action), ["retry", "report"]);
  const unchecked = emptyBlock({ ...base, kind: "calendar", state: { ...state("network"), checkedAt: null }, canCreate: true });
  assert.equal(unchecked?.text, `Can't connect to ${HOST}.`);
});

test("a running refresh shows Checking or Syncing", () => {
  const running = { accountId: 1, syncing: true, first: true, error: "network" };
  assert.deepEqual(emptyBlock({ ...base, kind: "calendar", state: running, canCreate: true }), {
    tone: "checking",
    text: `Checking ${HOST}…`,
    actions: [],
    refused: [],
  });
  const first = emptyBlock({ ...base, kind: "contacts", state: { ...running, error: null }, canCreate: true });
  assert.equal(first?.text, `Syncing contacts from ${HOST}…`);
});

test("labels, names and the creating line", () => {
  assert.equal(createLabel("calendar"), "Create a calendar…");
  assert.equal(defaultName("calendar"), "Calendar");
  assert.equal(defaultName("contacts"), "Contacts");
  assert.equal(blockLabel("Personal", "calendar", HOST), `Personal: no calendars on ${HOST}`);
  assert.equal(creatingText({ name: "Home", creating: true }, HOST), "Creating…");
  assert.equal(creatingText({ name: "Home", creating: true, waiting: true }, HOST), `Waiting to create Home on ${HOST}`);
  assert.equal(creatingText({ name: "Home" }, HOST), null);
});

test("the dialog picks the first colour no calendar uses", () => {
  const palette = ["#0F766E", "#4F46E5", "#B45309"];
  assert.equal(nextColour(palette, []), "#0F766E");
  assert.equal(nextColour(palette, ["#0f766e", null]), "#4F46E5");
  assert.equal(nextColour(palette, palette), "#0F766E");
  assert.equal(nextColour([], []), "#0f766e");
});
