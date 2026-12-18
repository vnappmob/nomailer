// Unit tests for the collapse of the command bar into More (card ux-67).
// Run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { collapseOrder, hiddenFor, overflowItems, visibleWidth, withOverflow } from "../src/lib/commandFit.ts";

const c = (id, width = 60) => ({ id, width });
/** The Mail bar: Sync, then Delete…Move to; Reply…Forward; Unread…Pin; Rules, Automatic replies; More. */
const mail = (available) => ({
  available,
  gap: 4,
  sep: 18,
  primary: 130,
  more: 56,
  moreAlways: true,
  sync: c("sync"),
  groups: [
    [c("delete"), c("archive"), c("move")],
    [c("reply"), c("replyAll"), c("forward")],
    [c("read"), c("flag"), c("snooze"), c("pin")],
    [c("rules"), c("autoReplies", 120)],
  ],
  trailing: [],
});

test("commands leave from the right end, Sync last", () => {
  assert.deepEqual(collapseOrder(["sync", "a", "b", "c"], "sync"), ["c", "b", "a", "sync"]);
  assert.deepEqual(collapseOrder(["a", "b"]), ["b", "a"]);
});

test("nothing is hidden while the bar fits", () => {
  const m = mail(2000);
  assert.equal(hiddenFor(m).size, 0);
  assert.ok(visibleWidth(m, new Set()) <= 2000);
});

test("Mail collapses in the agreed order", () => {
  const order = ["autoReplies", "rules", "pin", "snooze", "flag", "read", "forward", "replyAll", "reply", "move", "archive", "delete", "sync"];
  const full = visibleWidth(mail(0), new Set());
  let last = 0;
  for (let w = full; w >= 200; w -= 10) {
    const hidden = hiddenFor(mail(w));
    // Always a prefix of the order.
    assert.deepEqual([...hidden], order.slice(0, hidden.size), `at ${w}`);
    assert.ok(hidden.size >= last, "narrowing never brings a command back");
    last = hidden.size;
  }
  assert.ok(last > 0);
});

test("widening brings commands back in reverse order", () => {
  const sizes = [];
  for (let w = 200; w <= 1000; w += 10) sizes.push(hiddenFor(mail(w)).size);
  for (let i = 1; i < sizes.length; i++) assert.ok(sizes[i] <= sizes[i - 1]);
});

test("what is left fits, and one more command would not have been needed to hide", () => {
  for (let w = 250; w < 900; w += 7) {
    const m = mail(w);
    const hidden = hiddenFor(m);
    assert.ok(visibleWidth(m, hidden) <= w + 0.5, `fits at ${w}`);
    if (hidden.size > 0) {
      const order = [...hidden];
      const lessOne = new Set(order.slice(0, -1));
      assert.ok(visibleWidth(m, lessOne) > w + 0.5, `the last hidden command was needed at ${w}`);
    }
  }
});

test("a group's separator goes with its commands", () => {
  const m = mail(0);
  const full = visibleWidth(m, new Set());
  // Rules (60) and Automatic replies (120) with their gaps and the group's separator (18 plus its gap).
  const without = visibleWidth(m, new Set(["rules", "autoReplies"]));
  assert.equal(full - without, 60 + 120 + 18 + 4 * 3 - 0);
  // One command of the group left: its separator stays.
  const one = visibleWidth(m, new Set(["autoReplies"]));
  assert.equal(full - one, 120 + 4);
});

test("New message and More never collapse", () => {
  const m = mail(0);
  const hidden = hiddenFor(m);
  assert.ok(!hidden.has("new") && !hidden.has("more"));
  assert.equal(hidden.size, 13);
});

test("a More that appears only when needed is not counted until something is hidden", () => {
  const m = { ...mail(2000), moreAlways: false };
  const without = visibleWidth(m, new Set());
  assert.equal(visibleWidth({ ...m, moreAlways: true }, new Set()), without + m.more + m.gap);
});

test("overflow items follow the bar order with the command's icon, hint and state", () => {
  let closed = 0;
  let ran = null;
  const anchor = {};
  const items = overflowItems(
    [
      { id: "read", label: "Unread", icon: "unread", title: "", hint: "⌘U", run: (a) => (ran = a) },
      { id: "flag", label: "Flag", icon: "flag", title: "", pressed: true, run: () => {} },
      { id: "sync", label: "Syncing…", icon: "sync", title: "", pressed: true, busy: true, run: () => {} },
      { id: "delete", label: "Delete", icon: "trash", title: "", disabled: true, danger: true, run: () => {} },
    ],
    anchor,
    () => closed++,
  );
  assert.deepEqual(items.map((i) => i.label), ["Unread", "Flag", "Syncing…", "Delete"]);
  assert.equal(items[0].icon, "unread");
  assert.equal(items[0].hint, "⌘U");
  assert.equal(items[0].checked, undefined);
  assert.equal(items[1].checked, true);
  assert.equal(items[2].checked, undefined, "a running Sync is not a check mark");
  assert.equal(items[3].disabled, true);
  items[0].onselect();
  assert.equal(closed, 1);
  assert.equal(ran, anchor, "a command that opens a menu opens it under More");
});

test("More's menu: hidden commands, a separator, then More's own items", () => {
  const own = [{ label: "Sync", onselect() {} }, { label: "Settings…", onselect() {} }];
  assert.deepEqual(withOverflow([], own), own);
  const menu = withOverflow([{ label: "Rules", onselect() {} }], own);
  assert.deepEqual(menu.map((i) => i.label), ["Rules", "Sync", "Settings…"]);
  assert.equal(menu[1].separator, true);
  assert.equal(menu[2].separator, undefined);
});

test("a kept trailing command (My Day, ux-118) never leaves the bar", () => {
  const m = { ...mail(300), trailing: [{ id: "myDay", width: 64, keep: true }] };
  const hidden = hiddenFor(m);
  assert.equal(hidden.has("myDay"), false);
  assert.ok(hidden.has("autoReplies"));
});

test("a rebuilt bar of the same commands has the same shape, a changed one does not (card perf-09)", async () => {
  const { commandShape } = await import("../src/lib/commandFit.ts");
  const bar = () => [
    { id: "new", label: "New message", icon: "mail", menu: {} },
    { id: "reply", label: "Reply", icon: "reply", disabled: true, run() {} },
    undefined,
  ];
  assert.equal(commandShape(bar()), commandShape(bar()));
  const enabled = bar();
  enabled[1] = { ...enabled[1], disabled: false };
  assert.notEqual(commandShape(enabled), commandShape(bar()));
  const relabelled = bar();
  relabelled[0] = { ...relabelled[0], label: "New" };
  assert.notEqual(commandShape(relabelled), commandShape(bar()));
  const busy = bar();
  busy[1] = { ...busy[1], busy: true };
  assert.notEqual(commandShape(busy), commandShape(bar()));
});
