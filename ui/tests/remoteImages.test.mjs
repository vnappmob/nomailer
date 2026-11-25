// Unit tests for the remote-image notice (card ux-45, D52). Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { imageNotice } from "../src/lib/remoteImages.ts";

const base = {
  subject: "s",
  from: [{ name: "News", email: "news@shop.example.test" }],
  to: [],
  cc: [],
  date: null,
  text: null,
  html: "<p>x</p>",
  blockedRemote: 2,
  remotePolicy: "ask",
  images: "blocked",
  trust: true,
  trustDomain: "shop.example.test",
  attachments: [],
};
const labels = (n) => (n.kind === "blocked" ? n.choices.map((c) => c.label) : []);

test("blocked under ask: this message, the sender, the domain, settings", () => {
  const n = imageNotice(base, 0, true, true);
  assert.equal(n.kind, "blocked");
  assert.deepEqual(labels(n), [
    "Show images",
    "Always from news@shop.example.test",
    "Always from @shop.example.test",
    "Privacy settings…",
  ]);
});

test("no domain choice for a public provider, none at all on the web", () => {
  assert.deepEqual(labels(imageNotice({ ...base, trustDomain: null }, 0, true, true)), [
    "Show images",
    "Always from news@shop.example.test",
    "Privacy settings…",
  ]);
  assert.deepEqual(labels(imageNotice({ ...base, trust: false, trustDomain: null }, 0, true, true)), ["Show images"]);
});

test("Never load offers only the settings", () => {
  assert.deepEqual(labels(imageNotice({ ...base, remotePolicy: "block" }, 0, true, true)), ["Privacy settings…"]);
});

test("Junk explains and offers nothing", () => {
  const n = imageNotice({ ...base, images: "junk" }, 0, true, true);
  assert.equal(n.kind, "junk");
  assert.match(n.text, /never loaded in Junk/);
});

test("allowed: nothing, or one muted line without a choice", () => {
  assert.equal(imageNotice({ ...base, images: "allowed", blockedRemote: 0 }, 0, true, true).kind, "none");
  const failed = imageNotice({ ...base, images: "allowed", blockedRemote: 0 }, 1, true, true);
  assert.deepEqual(failed, { kind: "partial", text: "1 picture could not be loaded securely." });
  assert.equal(imageNotice({ ...base, images: "allowed", blockedRemote: 1 }, 0, true, true).kind, "partial");
});

test("an answer without `images` reads as before", () => {
  const { images: _i, trust: _t, trustDomain: _d, ...old } = base;
  assert.equal(imageNotice(old, 0, true, false).kind, "blocked");
  assert.equal(imageNotice({ ...old, blockedRemote: 0 }, 0, true, false).kind, "none");
});
