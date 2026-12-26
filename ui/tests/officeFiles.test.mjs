/** Word, Excel and PowerPoint attachments: which way a click opens them (card ux-142, D120). */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { needsNoAppDialog, NO_APP, officeKindText, officeSupport, officeWays, openOffice } from "../src/lib/officeFiles.ts";

const stored = (value) => (globalThis.localStorage = { getItem: () => value, setItem() {} });
const desktop = { showsOfficeFiles: true };

test("three formats are shown, older ones are left to other apps", () => {
  for (const name of ["a.docx", "A.XLSX", "b.c.pptx", "m.docm", "m.xlsm", "m.pptm"]) assert.equal(officeSupport(name), "shown", name);
  for (const name of ["a.doc", "a.xls", "a.ppt", "a.xlsb", "a.ODS"]) assert.equal(officeSupport(name), "legacy", name);
  for (const name of ["a.pdf", "docx", "", "a.docx.exe", "a.constructor"]) assert.equal(officeSupport(name), null, name);
});

test("a click opens the way of the setting, and the menu offers the other", () => {
  stored(null);
  assert.deepEqual(officeWays(desktop, "a.docx"), { here: true, other: "Open in default app" });
  stored("system");
  assert.deepEqual(officeWays(desktop, "a.docx"), { here: false, other: "Open in NoMailer" });
  stored("nonsense");
  assert.equal(officeWays(desktop, "a.docx").here, true);
  assert.equal(officeWays(desktop, "a.xls"), null);
  assert.equal(officeWays(desktop, "a.pdf"), null);
  assert.equal(officeWays({ showsOfficeFiles: false }, "a.docx"), null);
});

test("the shell's answer for a missing app is known by its text", () => {
  const rust = readFileSync(new URL("../../apps/desktop/src/files.rs", import.meta.url), "utf8");
  assert.ok(rust.includes(`"${NO_APP}"`));
  assert.equal(needsNoAppDialog("a.pptx", NO_APP), true);
  assert.equal(needsNoAppDialog("a.ppt", NO_APP), true);
  assert.equal(needsNoAppDialog("a.xyz", NO_APP), false);
  assert.equal(needsNoAppDialog("a.pptx", "Opened a.pptx."), false);
  assert.equal(officeKindText("q4.pptx"), "PowerPoint files (.pptx)");
});

test("a window that cannot open says why", async () => {
  const file = { kind: "message", emailId: 1, index: 0 };
  assert.equal(await openOffice({ openOfficeFile: async () => {} }, file, "a.docx"), null);
  assert.equal(await openOffice({ openOfficeFile: async () => { throw new Error("No."); } }, file, "a.docx"), "No.");
});
