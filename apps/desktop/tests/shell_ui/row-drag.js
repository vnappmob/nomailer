// A plain drag of a message row reaches a folder in a real WKWebView (card
// ux-13). In the desktop app the shell's own drag-and-drop handler takes the
// drops of HTML5 drag and drop, so the row's drag is tracked from pointer
// events. A native drag cannot be started from a hidden window, so the
// pointer events are dispatched as the DOM would deliver them; this proves
// the page-side path (hit test of the folder row, the drop outline, the
// ghost, the queued move, one row and a selection) in WebKit under the app's
// content security policy, not the native hand-over.
const rows = await qa.wait(() => qa.all("button.row").length >= 3 && qa.all("button.row"), "message rows");
const folder = await qa.wait(() => qa.q("button[data-folder='6']"), "the Projects folder");
const moves = () =>
  window.__nomailerStub.calls.filter((c) => c.method === "moveEmail" || c.method === "moveConversation").map((c) => c.args);
const point = (el) => {
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
};
const fire = (target, type, p, extra = {}) =>
  target.dispatchEvent(
    new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, button: 0, clientX: p.x, clientY: p.y, ...extra }),
  );
const tick = () => new Promise((r) => setTimeout(r, 30));

async function drag(row) {
  const a = point(row);
  const b = point(folder);
  fire(row, "pointerdown", a);
  fire(document, "pointermove", { x: a.x + 10, y: a.y + 3 });
  await tick();
  const ghost = qa.q(".drag-ghost");
  fire(document, "pointermove", b);
  await tick();
  const outlined = folder.classList.contains("drop");
  fire(document, "pointerup", b);
  await tick();
  return { ghost: ghost && ghost.textContent, outlined, ghostGone: !qa.q(".drag-ghost"), outlineGone: !folder.classList.contains("drop") };
}

const problems = [];
const one = await drag(rows[0]);
if (!one.ghost) problems.push("no ghost while dragging one row");
if (!one.outlined) problems.push("the folder showed no drop outline");
if (!one.ghostGone || !one.outlineGone) problems.push("ghost or outline left after the drop");
if (moves().length !== 1 || moves()[0][2] !== 6) problems.push(`one row: moves ${JSON.stringify(moves())}`);

// A selection: click, shift-click, then drag the middle row.
rows[0].click();
rows[2].dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, shiftKey: true }));
await tick();
const before = moves().length;
const several = await drag(qa.all("button.row")[1]);
if (several.ghost !== "3 messages") problems.push(`ghost for a selection: ${several.ghost}`);
if (moves().length - before !== 3) problems.push(`selection: ${moves().length - before} moves`);
qa.note(JSON.stringify({ one, several }));
qa.expect(problems.length === 0, problems.join("; "));
return { one, several };
