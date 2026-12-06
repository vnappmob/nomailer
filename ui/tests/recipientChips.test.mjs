import { test } from "node:test";
import assert from "node:assert/strict";

import {
  domainOf,
  externalRecipients,
  insertRecipient,
  isUnresolved,
  moveRecipient,
  nameList,
  parseRecipients,
  recipientText,
} from "../src/lib/recipients.ts";
import { applyChoice, checkNames, hasUnresolved } from "../src/lib/checkNames.ts";

const r = (text) => parseRecipients(text);
const boxes = (to = "", cc = "", bcc = "") => ({ to: r(to), cc: r(cc), bcc: r(bcc) });
const emails = (list) => list.map((x) => x.email);

test("a chip is edited as `Name <address>` and read back", () => {
  const [chip] = r("Duc Pham <duc.pham@example.test>");
  assert.equal(recipientText(chip), "Duc Pham <duc.pham@example.test>");
  assert.equal(recipientText(r("plain@example.test")[0]), "plain@example.test");
  assert.equal(recipientText(r("lan")[0]), "lan");
});

test("a name without an @ is unresolved; a broken address is only invalid", () => {
  assert.equal(isUnresolved(r("lan")[0]), true);
  assert.equal(isUnresolved(r("lan@")[0]), false);
  assert.equal(isUnresolved(r("lan@example.test")[0]), false);
});

test("moving a chip to another box takes it from the source and keeps order", () => {
  const b = boxes("a@example.test, b@example.test, c@example.test", "x@example.test");
  const next = moveRecipient(b, "to", 1, "cc", 0, false);
  assert.deepEqual(emails(next.to), ["a@example.test", "c@example.test"]);
  assert.deepEqual(emails(next.cc), ["b@example.test", "x@example.test"]);
  // The input is not changed.
  assert.deepEqual(emails(b.to), ["a@example.test", "b@example.test", "c@example.test"]);
});

test("copying leaves the source; an address already in the target is not repeated", () => {
  const b = boxes("a@example.test", "A@Example.test");
  const copied = moveRecipient(b, "to", 0, "bcc", 5, true);
  assert.deepEqual(emails(copied.to), ["a@example.test"]);
  assert.deepEqual(emails(copied.bcc), ["a@example.test"]);
  const moved = moveRecipient(b, "to", 0, "cc", 0, false);
  assert.deepEqual(emails(moved.to), []);
  assert.deepEqual(emails(moved.cc), ["A@Example.test"]);
});

test("reordering within a box counts the position before the chip left", () => {
  const b = boxes("a@example.test, b@example.test, c@example.test");
  assert.deepEqual(emails(moveRecipient(b, "to", 0, "to", 3, false).to), ["b@example.test", "c@example.test", "a@example.test"]);
  assert.deepEqual(emails(moveRecipient(b, "to", 2, "to", 0, false).to), ["c@example.test", "a@example.test", "b@example.test"]);
  // Dropped where it already is: unchanged.
  assert.deepEqual(emails(moveRecipient(b, "to", 1, "to", 2, false).to), ["a@example.test", "b@example.test", "c@example.test"]);
  assert.equal(moveRecipient(b, "to", 1, "to", 0, true), b);
  assert.equal(moveRecipient(b, "to", 9, "cc", 0, false), b);
});

test("insert clamps the position", () => {
  const out = insertRecipient(r("a@example.test"), r("z@example.test")[0], 99);
  assert.deepEqual(emails(out), ["a@example.test", "z@example.test"]);
});

test("external: the domain must differ from every own domain, exactly", () => {
  const list = r("a@example.test, b@sales.example.test, c@Partner.test, odd, d@EXAMPLE.test");
  assert.equal(domainOf("c@Partner.test"), "partner.test");
  assert.equal(domainOf("nope"), null);
  assert.deepEqual(emails(externalRecipients(list, ["example.test"])), ["b@sales.example.test", "c@Partner.test"]);
  assert.deepEqual(emails(externalRecipients(list, ["example.test", "partner.test", "sales.example.test"])), []);
});

test("the names of outsiders: three, then a count", () => {
  const list = r("A <a@x.test>, B <b@x.test>, C <c@x.test>, D <d@x.test>, e@x.test");
  assert.equal(nameList(list.slice(0, 2)), "A, B");
  assert.equal(nameList(list), "A, B, C +2 more");
});

const person = (name, email, kind = "contact") => ({ kind, name, email, detail: null, members: [] });

function bridgeWith(table) {
  const asked = [];
  return {
    asked,
    suggestRecipients: async (account, query) => {
      asked.push([account, query]);
      if (query === "boom") throw new Error("store");
      return table[query] ?? [];
    },
  };
}

test("check names: one match replaces the name, several ask, none stay", async () => {
  const bridge = bridgeWith({
    bao: [person("Bao Hoang", "bao@example.test")],
    lan: [person("Lan Nguyen", "lan.nguyen@example.test"), person("Lan Tran", "lan.tran@harbor.test", "recent")],
  });
  const b = boxes("lan, bao, ghost, kept@example.test", "bao");
  assert.equal(hasUnresolved(b), true);
  const found = await checkNames(bridge, 7, b);
  assert.deepEqual(emails(found.boxes.to), ["lan", "bao@example.test", "ghost", "kept@example.test"]);
  assert.deepEqual(emails(found.boxes.cc), ["bao@example.test"]);
  assert.deepEqual(found.questions.map((q) => [q.box, q.text, q.options.length]), [["to", "lan", 2]]);
  assert.deepEqual(found.unresolved, ["ghost"]);
  assert.deepEqual(bridge.asked.map((x) => x[0]), [7, 7, 7, 7]);
  assert.equal(hasUnresolved(boxes("a@example.test, a@")), false);
});

test("check names: a failing lookup leaves the name unresolved", async () => {
  const found = await checkNames(bridgeWith({}), 1, boxes("boom"));
  assert.deepEqual(found.unresolved, ["boom"]);
});

test("a chosen person replaces the name without repeating an address", () => {
  const b = boxes("lan, lan.nguyen@example.test, z@example.test");
  const next = applyChoice(b, "to", "lan", person("Lan Nguyen", "LAN.NGUYEN@example.test"));
  assert.deepEqual(emails(next.to), ["lan.nguyen@example.test", "z@example.test"]);
  assert.equal(applyChoice(b, "cc", "lan", person("x", "x@example.test")), b);
  const group = { kind: "group", name: "Team", email: "", detail: null, members: [{ name: "A", email: "a@example.test" }, { name: null, email: "b@example.test" }] };
  assert.deepEqual(emails(applyChoice(boxes("team"), "to", "team", group).to), ["a@example.test", "b@example.test"]);
});
