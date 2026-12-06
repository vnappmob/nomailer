// Window scoping and the attach path of the desktop file-drop listeners (card ux-92).
import assert from "node:assert/strict";
import { test } from "node:test";
import { attachmentDrops, fileDrops, pictureDrops } from "../src/bridge/dropListeners.ts";

/**
 * Tauri's delivery as read from `tauri` 2.12.7: a drag-and-drop event is
 * emitted to one window label; a listener of that window receives it, and so
 * does a listener with the target `Any` (the global `listen`), in every window.
 */
function hub() {
  const listeners = [];
  const calls = [];
  const deps = (label, { scoped, invoke }) => ({
    listen: (event, handler) => {
      const entry = { event, handler, label: scoped ? label : null };
      listeners.push(entry);
      return Promise.resolve(() => listeners.splice(listeners.indexOf(entry), 1));
    },
    invoke: (command, args) => {
      calls.push({ label, command, args });
      return invoke(command, args);
    },
    invokeChecked: (command, args) => {
      calls.push({ label, command, args });
      return invoke(command, args);
    },
    mac: () => true,
    scale: () => 1,
  });
  const emit = async (label, event, payload) => {
    for (const l of [...listeners]) {
      if (l.event === event && (l.label === null || l.label === label)) await l.handler({ payload });
    }
  };
  return { deps, emit, calls };
}

const ok = (value) => () => Promise.resolve(value);

test("a drop on a composer window does not reach the main window's message-file handler", async () => {
  const h = hub();
  const mainEvents = [];
  await fileDrops(h.deps("main", { scoped: true, invoke: ok(null) }), (e) => mainEvents.push(e.type));
  await attachmentDrops(h.deps("composer-1", { scoped: true, invoke: ok([]) }), () => {}, () => 5);
  await h.emit("composer-1", "tauri://drag-enter", { paths: ["/x/a.pdf"], position: { x: 1, y: 1 } });
  await h.emit("composer-1", "tauri://drag-drop", { paths: ["/x/a.pdf"], position: { x: 1, y: 1 } });
  assert.deepEqual(mainEvents, [], "the main window saw nothing");
  await h.emit("main", "tauri://drag-drop", { paths: ["/x/a.pdf"], position: { x: 1, y: 1 } });
  assert.deepEqual(mainEvents, ["leave", "error"], "its own drops still count");
});

test("the model of the old wiring shows the bug: a listener of every window hears the composer's drop", async () => {
  const h = hub();
  const mainEvents = [];
  await fileDrops(h.deps("main", { scoped: false, invoke: ok(null) }), (e) => mainEvents.push(e.type));
  await h.emit("composer-1", "tauri://drag-drop", { paths: ["/x/a.pdf"], position: { x: 1, y: 1 } });
  assert.deepEqual(mainEvents, ["leave", "error"]);
});

test("a message file dropped on the main window is opened there", async () => {
  const h = hub();
  const seen = [];
  await fileDrops(
    h.deps("main", { scoped: true, invoke: ok({ token: "t", name: "m.eml", size: 1 }) }),
    (e) => seen.push(e.type),
  );
  await h.emit("main", "tauri://drag-drop", { paths: ["/x/m.EML"], position: { x: 1, y: 1 } });
  assert.deepEqual(seen, ["leave", "opened"]);
  assert.deepEqual(h.calls.map((c) => [c.command, c.args.path]), [["eml_open_path", "/x/m.EML"]]);
});

test("every non-picture file dropped on a composer is attached to its draft, and no path reaches the handler", async () => {
  const h = hub();
  const events = [];
  const chips = [{ id: 1, name: "a.pdf", contentType: "application/pdf", size: 3 }];
  await attachmentDrops(
    h.deps("composer-1", {
      scoped: true,
      invoke: (_c, args) =>
        args.path === "/x/big.zip" ? Promise.reject(new Error("big.zip is too large.")) : Promise.resolve(chips),
    }),
    (e) => events.push(e),
    () => 42,
  );
  await h.emit("composer-1", "tauri://drag-enter", { paths: ["/x/a.pdf", "/x/p.png"], position: { x: 0, y: 0 } });
  await h.emit("composer-1", "tauri://drag-drop", {
    paths: ["/x/a.pdf", "/x/big.zip", "/x/p.png", "/x/notes.docx"],
    position: { x: 0, y: 0 },
  });
  assert.deepEqual(
    h.calls.map((c) => [c.command, c.args.draftId, c.args.path]),
    [
      ["attach_dropped_file", 42, "/x/a.pdf"],
      ["attach_dropped_file", 42, "/x/big.zip"],
      ["attach_dropped_file", 42, "/x/notes.docx"],
    ],
    "pictures are not attached by this listener",
  );
  assert.equal(events[0].type, "over");
  assert.deepEqual(events[1], { type: "attached", attachments: chips, failed: ["big.zip is too large."] });
  assert.ok(!JSON.stringify(events).includes("/x/"), "no path reaches the page");
});

test("a drag of pictures only does not light the file highlight, and its drop is ignored here", async () => {
  const h = hub();
  const events = [];
  await attachmentDrops(h.deps("composer-1", { scoped: true, invoke: ok([]) }), (e) => events.push(e.type), () => 1);
  await h.emit("composer-1", "tauri://drag-enter", { paths: ["/x/p.png"], position: { x: 0, y: 0 } });
  await h.emit("composer-1", "tauri://drag-drop", { paths: ["/x/p.png"], position: { x: 0, y: 0 } });
  assert.deepEqual(events, ["leave"]);
  assert.equal(h.calls.length, 0);
});

test("pictures dropped on a composer arrive as File objects through read_dropped_picture", async () => {
  const h = hub();
  const events = [];
  await pictureDrops(
    h.deps("composer-1", { scoped: true, invoke: ok(new Uint8Array([1, 2, 3]).buffer) }),
    (e) => events.push(e),
  );
  await h.emit("composer-1", "tauri://drag-drop", { paths: ["/x/p.png", "/x/a.pdf"], position: { x: 4, y: 5 } });
  assert.deepEqual(h.calls.map((c) => [c.command, c.args.path]), [["read_dropped_picture", "/x/p.png"]]);
  assert.equal(events[0].type, "dropped");
  assert.equal(events[0].files[0].name, "p.png");
  assert.equal(events[0].files[0].type, "image/png");
  assert.deepEqual([events[0].x, events[0].y], [4, 5]);
});
