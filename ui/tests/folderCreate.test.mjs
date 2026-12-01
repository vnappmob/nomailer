import { test } from "node:test";
import assert from "node:assert/strict";
import { accountCreatesFolders, canCreateSubfolder, canCreateTopLevel } from "../src/lib/folderCreate.ts";

test("an account that provides mail can create folders unless it says otherwise", () => {
  assert.equal(accountCreatesFolders({}), true);
  assert.equal(accountCreatesFolders({ mail: true, canCreateFolders: true }), true);
  assert.equal(accountCreatesFolders({ canCreateFolders: false }), false);
  assert.equal(accountCreatesFolders({ mail: false }), false);
});

test("the top level is for the user's own accounts only", () => {
  assert.equal(canCreateTopLevel({ parentId: null }), true);
  assert.equal(canCreateTopLevel({}), true);
  assert.equal(canCreateTopLevel({ parentId: 3 }), false);
  assert.equal(canCreateTopLevel({ canCreateFolders: false }), false);
});

test("a subfolder follows the folder's rights and place", () => {
  const a = {};
  assert.equal(canCreateSubfolder(a, { local: false, rights: null }), true);
  assert.equal(canCreateSubfolder(a, {}), true);
  assert.equal(canCreateSubfolder(a, { rights: ["mayReadItems", "mayCreateChild"] }), true);
  assert.equal(canCreateSubfolder(a, { rights: ["mayReadItems"] }), false);
  assert.equal(canCreateSubfolder(a, { local: true, rights: null }), false);
  assert.equal(canCreateSubfolder({ canCreateFolders: false }, {}), false);
});
