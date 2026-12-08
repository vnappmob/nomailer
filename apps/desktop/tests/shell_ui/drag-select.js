// Press and drag to select in a real WKWebView (card ux-109). A hidden window
// gets no real mouse, so the pointer events are dispatched as the DOM would
// deliver them; this proves the page-side gesture (a vertical move selects a
// range, the reading pane changes on release, Escape gives the selection
// back, a sideways move still drags to a folder) and the look of a selected
// block (rounded at its ends, --line-selected inside) under the app's content
// security policy, not WebKit's own handling of a physical mouse.
const rows = await qa.wait(() => qa.all("button.row").length >= 6 && qa.all("button.row"), "message rows");
const point = (el) => {
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
};
const fire = (target, type, p, extra = {}) =>
  target.dispatchEvent(
    new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", button: 0, clientX: p.x, clientY: p.y, ...extra }),
  );
const tick = () => new Promise((r) => setTimeout(r, 30));
const selected = () => qa.all("button.row.multi").map((r) => r.id);
const ids = rows.map((r) => r.id);
const problems = [];
const seen = {};

// Press on row 2, move down past the threshold, then over row 5.
const a = point(rows[1]);
fire(rows[1], "pointerdown", a, { buttons: 1 });
fire(document, "pointermove", { x: a.x + 1, y: a.y + 8 }, { buttons: 1 });
await tick();
fire(document, "pointermove", point(rows[4]), { buttons: 1 });
await tick();
seen.live = selected();
if (JSON.stringify(seen.live) !== JSON.stringify(ids.slice(1, 5))) problems.push(`live range: ${JSON.stringify(seen.live)}`);
if (qa.q(".drag-ghost")) problems.push("a drag ghost appeared");
if (qa.q("#pane-reader .summary")) problems.push("the reading pane changed during the drag");

// The look: rounded at the ends, the hairline inside in --line-selected.
const probe = document.createElement("div");
probe.style.color = "var(--line-selected)";
qa.q(".viewport").append(probe);
const line = getComputedStyle(probe).color;
probe.remove();
const look = (id) => {
  const r = document.getElementById(id);
  return { tl: getComputedStyle(r).borderTopLeftRadius, bl: getComputedStyle(r).borderBottomLeftRadius, hairline: getComputedStyle(r, "::before").borderTopColor };
};
seen.look = { first: look(ids[1]), middle: look(ids[2]), last: look(ids[4]), line };
if (seen.look.first.tl !== "8px" || seen.look.first.bl !== "0px") problems.push(`first row corners: ${JSON.stringify(seen.look.first)}`);
if (seen.look.middle.tl !== "0px" || seen.look.middle.hairline !== line) problems.push(`middle row: ${JSON.stringify(seen.look.middle)}`);
if (seen.look.last.bl !== "8px") problems.push(`last row corners: ${JSON.stringify(seen.look.last)}`);

// Release: the selection pane.
fire(document, "pointerup", point(rows[4]));
rows[4].dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
await tick();
seen.released = selected();
if (JSON.stringify(seen.released) !== JSON.stringify(ids.slice(1, 5))) problems.push(`after release: ${JSON.stringify(seen.released)}`);
if (!(await qa.wait(() => qa.q("#pane-reader .summary"), "the selection pane").catch(() => null))) problems.push("no selection pane after release");

// Escape during a second drag gives the four rows back.
const c = point(rows[0]);
fire(rows[0], "pointerdown", c, { buttons: 1 });
fire(document, "pointermove", { x: c.x, y: c.y + 8 }, { buttons: 1 });
await tick();
fire(document, "pointermove", point(rows[2]), { buttons: 1 });
await tick();
seen.second = selected();
document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
fire(document, "pointerup", point(rows[2]));
await tick();
seen.escaped = selected();
if (JSON.stringify(seen.second) !== JSON.stringify(ids.slice(0, 3))) problems.push(`second range: ${JSON.stringify(seen.second)}`);
if (JSON.stringify(seen.escaped) !== JSON.stringify(ids.slice(1, 5))) problems.push(`after Escape: ${JSON.stringify(seen.escaped)}`);

// A sideways move still drags to a folder.
const d = point(rows[3]);
fire(rows[3], "pointerdown", d, { buttons: 1 });
fire(document, "pointermove", { x: d.x - 10, y: d.y + 2 }, { buttons: 1 });
await tick();
seen.ghost = qa.q(".drag-ghost") !== null;
if (!seen.ghost) problems.push("no drag ghost for a sideways move");
document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
fire(document, "pointerup", d);
await tick();

qa.note(JSON.stringify(seen));
qa.expect(problems.length === 0, problems.join("; "));
return seen;
