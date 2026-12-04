// Unit tests for pairing a calendars and contacts account after it was
// added (card ux-82). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { davAddressOf, mailChoices, pairOffers, sameAddress, showUnderFor, showUnderHint, unpairNotes } from "../src/lib/dav.ts";

const work = { id: 1, name: "Work", username: "minh.tran@example.test", calendar: false, contacts: false };
const pers = { id: 2, name: "Personal", username: "Minh@Home.example.test", calendar: false, contacts: false };
const linked = { id: 3, name: "Team", username: "minh@home.example.test", parentId: 1 };
const sub = { id: 4, name: "Holidays", username: "", mail: false };
const dav = (extra = {}) => ({
  id: 5,
  name: "minh@home.example.test",
  username: "minh@home.example.test",
  mail: false,
  host: "cal.home.example.test",
  dav: { address: "minh@home.example.test" },
  ...extra,
});

test("addresses compare ignoring case and spaces, never empty", () => {
  assert.equal(sameAddress(" A@Example.test", "a@example.test "), true);
  assert.equal(sameAddress("", ""), false);
  assert.equal(sameAddress(null, "a@example.test"), false);
});

test("the address of a calendar account is the one it was added with, else its user name", () => {
  assert.equal(davAddressOf(dav({ username: "minh" })), "minh@home.example.test");
  assert.equal(davAddressOf({ username: "minh", dav: { address: "" } }), "minh");
});

test("the choices are the user's own mail accounts, those with the address first", () => {
  const list = [work, pers, linked, sub, dav()];
  const out = mailChoices("minh@home.example.test", list);
  assert.deepEqual(
    out.map((c) => [c.account.id, c.same]),
    [
      [2, true],
      [1, false],
    ],
  );
});

test("Show under picks the mail account whose address is the user name, as typed", () => {
  const list = [work, pers];
  assert.equal(showUnderFor("minh@home.example.test", list)?.id, 2);
  assert.equal(showUnderFor("MINH.TRAN@example.test", list)?.id, 1);
  assert.equal(showUnderFor("minh", list), null);
  assert.equal(showUnderFor("", list), null);
});

test("the Show under hint names where invitations are sent from when the address differs", () => {
  assert.equal(
    showUnderHint(pers, "minh@home.example.test"),
    "Same address as Personal. Its calendars and contacts appear under Personal, and invitations are sent through it.",
  );
  assert.equal(
    showUnderHint(work, "minh"),
    "Its calendars and contacts appear under Work. Invitations will be sent from minh.tran@example.test.",
  );
});

test("a mail account offers to pair each unpaired calendar account with its address", () => {
  const other = dav({ id: 6, host: "dav.example.test", dav: { address: "MINH@home.example.test" } });
  assert.deepEqual(
    pairOffers(pers, [work, pers, dav(), other]).map((a) => a.id),
    [5, 6],
  );
  assert.deepEqual(pairOffers(work, [work, pers, dav()]), []);
  // Not while it has a paired account, and not for a calendar account paired elsewhere.
  assert.deepEqual(pairOffers(pers, [work, pers, dav({ pairedWith: 2 }), other]), []);
  assert.deepEqual(pairOffers(pers, [work, pers, dav({ pairedWith: 1 })]), []);
  // Never on a linked account.
  assert.deepEqual(pairOffers(linked, [linked, dav()]), []);
});

test("unpairing asks only when the password is shared or no mail account has the address", () => {
  const own = dav({ pairedWith: 2, pairedSecret: false });
  assert.deepEqual(unpairNotes(own, [work, pers, own]), { password: false, sender: pers, asks: false });
  const shared = dav({ pairedWith: 2, pairedSecret: true });
  assert.deepEqual(unpairNotes(shared, [work, pers, shared]), { password: true, sender: pers, asks: true });
  const elsewhere = dav({ pairedWith: 1, pairedSecret: false });
  assert.deepEqual(unpairNotes(elsewhere, [work, elsewhere]), { password: false, sender: null, asks: true });
});
