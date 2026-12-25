// Unit tests for the Settings search; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { INDEX, searchSettings } from "../src/settings/search.ts";

test("an empty query matches nothing", () => {
  assert.deepEqual(searchSettings(""), []);
  assert.deepEqual(searchSettings("   "), []);
});

test("a page title finds the page first", () => {
  const hits = searchSettings("privacy");
  assert.equal(hits[0].page, "privacy");
  assert.equal(hits[0].within, "");
});

test("a setting is found by its label and by a related word", () => {
  assert.equal(searchSettings("ribbon")[0].title, "Toolbar");
  assert.equal(searchSettings("simplified")[0].page, "appearance");
  assert.equal(searchSettings("dock")[0].page, "notifications");
  assert.equal(searchSettings("rename")[0].page, "accounts");
  assert.equal(searchSettings("default account")[0].title, "Send new messages from");
});

test("every word must match, case and accents are ignored", () => {
  assert.equal(searchSettings("REMOTE pictures")[0].page, "privacy");
  assert.deepEqual(searchSettings("ribbon dock"), []);
  assert.equal(searchSettings("Notificatión")[0].page, "notifications");
});

test("the calendar and contacts settings are found", () => {
  assert.equal(searchSettings("week numbers")[0].page, "calendar");
  assert.equal(searchSettings("work hours")[0].page, "calendar");
  assert.equal(searchSettings("last name")[0].page, "contacts");
});

test("a query with no match gives an empty list", () => {
  assert.deepEqual(searchSettings("zzzz"), []);
});

test("every entry names a page of the window", () => {
  const pages = new Set([
    "accounts", "general", "appearance", "shortcuts", "calendar", "contacts", "compose", "signatures", "templates", "auto-replies", "rules", "categories",
    "notifications", "privacy", "import", "diagnostics", "about", "outlook",
  ]);
  for (const entry of INDEX) assert.ok(pages.has(entry.page), entry.title);
});

test("the words people use for moving from Outlook find its page (card ux-27)", () => {
  for (const q of ["outlook", "pst", "import", "migrate"]) {
    assert.ok(
      searchSettings(q).some((h) => h.page === "outlook" && h.within === ""),
      `"${q}" should find Moving from Outlook`,
    );
  }
});

test("the words people use for the default font find Compose (card ux-93)", () => {
  for (const q of ["compose", "font", "stationery", "default font", "reply font"]) {
    assert.ok(searchSettings(q).some((h) => h.page === "compose"), q);
  }
  assert.equal(searchSettings("compose")[0].page, "compose");
});

test("the words people use for links find Turn addresses into links (card ux-140)", () => {
  for (const q of ["link", "links", "address", "URL"]) {
    assert.ok(
      searchSettings(q).some((h) => h.page === "appearance" && h.title === "Turn addresses into links"),
      q,
    );
  }
});
