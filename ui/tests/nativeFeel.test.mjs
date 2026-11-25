// Unit tests for the native window behaviour; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { carriesFiles, contextMenuFor, installNativeFeel, isBrowserKey, isDevtoolsKey } from "../src/lib/nativeFeel.ts";

const keys = (over) => ({ key: "", code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });

test("chrome gets no context menu; text fields and selected text keep the platform's", () => {
  assert.equal(contextMenuFor({ editable: false, onSelection: false }), "none");
  assert.equal(contextMenuFor({ editable: true, onSelection: false }), "platform");
  assert.equal(contextMenuFor({ editable: false, onSelection: true }), "platform");
});

test("the developer tools key differs per platform", () => {
  assert.equal(isDevtoolsKey(keys({ code: "KeyI", key: "ˆ", metaKey: true, altKey: true }), true), true);
  assert.equal(isDevtoolsKey(keys({ code: "KeyI", metaKey: true, altKey: true }), false), false);
  assert.equal(isDevtoolsKey(keys({ code: "KeyI", ctrlKey: true, shiftKey: true }), false), true);
  assert.equal(isDevtoolsKey(keys({ code: "KeyI", ctrlKey: true, shiftKey: true }), true), false);
  assert.equal(isDevtoolsKey(keys({ code: "KeyI", metaKey: true }), true), false);
});

test("browser keys are listed, the app's own shortcuts are not", () => {
  for (const key of ["F5", "F12", "BrowserBack", "BrowserForward", "BrowserRefresh"]) {
    assert.equal(isBrowserKey(keys({ key })), true, key);
  }
  // Reply, Reply all, previous period, sync.
  assert.equal(isBrowserKey(keys({ key: "r", code: "KeyR", metaKey: true })), false);
  assert.equal(isBrowserKey(keys({ key: "R", code: "KeyR", metaKey: true, shiftKey: true })), false);
  assert.equal(isBrowserKey(keys({ key: "ArrowLeft", altKey: true })), false);
  assert.equal(isBrowserKey(keys({ key: "F9" })), false);
});

test("only drags that carry files count as file drops", () => {
  assert.equal(carriesFiles(["Files"]), true);
  assert.equal(carriesFiles(["text/plain", "application/x-nomailer-message"]), false);
});

function fakeWindow() {
  const handlers = {};
  return {
    handlers,
    document: { documentElement: { dataset: {} } },
    getSelection: () => null,
    addEventListener: (type, fn) => {
      (handlers[type] ??= []).push(fn);
    },
  };
}

function event(over) {
  return {
    defaultPrevented: false,
    target: null,
    preventDefault() {
      this.defaultPrevented = true;
    },
    ...over,
  };
}

test("installing marks the window and handles the events", () => {
  const win = fakeWindow();
  let opened = 0;
  installNativeFeel(win, { mac: true, openDevtools: () => opened++ });
  assert.equal(win.document.documentElement.dataset.native, "");

  const menu = event({});
  win.handlers.contextmenu[0](menu);
  assert.equal(menu.defaultPrevented, true, "chrome menu suppressed");

  const own = event({ defaultPrevented: true });
  own.preventDefault = () => assert.fail("a handled menu is left alone");
  win.handlers.contextmenu[0](own);

  const devtools = event(keys({ code: "KeyI", metaKey: true, altKey: true }));
  win.handlers.keydown[0](devtools);
  assert.equal(opened, 1);
  assert.equal(devtools.defaultPrevented, true);

  const reload = event(keys({ key: "F5" }));
  win.handlers.keydown[0](reload);
  assert.equal(reload.defaultPrevented, true);

  const reply = event(keys({ key: "r", code: "KeyR", metaKey: true }));
  win.handlers.keydown[0](reply);
  assert.equal(reply.defaultPrevented, false, "Cmd+R stays Reply");

  const files = { types: ["Files"], dropEffect: "copy" };
  const drop = event({ dataTransfer: files });
  win.handlers.drop[0](drop);
  assert.equal(drop.defaultPrevented, true);
  assert.equal(files.dropEffect, "none");

  const accepted = event({ defaultPrevented: true, dataTransfer: { types: ["Files"], dropEffect: "copy" } });
  win.handlers.dragover[0](accepted);
  assert.equal(accepted.dataTransfer.dropEffect, "copy", "a drop a component accepted is left alone");
});
