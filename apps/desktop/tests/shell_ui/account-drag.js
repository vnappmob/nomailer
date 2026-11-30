// Dragging an account reorders it in a real WKWebView and never shows the
// window's file-drop overlay (card ux-51). In the desktop app the shell's own
// drag-and-drop handler takes every HTML5 drag in the window, so the drag is
// tracked from pointer events. A native drag cannot be started from a hidden
// window, so the pointer events are dispatched as the DOM delivers them; this
// proves the page-side path (hit test, ghost, drop line, the queued order, no
// HTML5 draggable element, no overlay) under the app's content security
// policy, not the native hand-over.
const orders = () => window.__nomailerStub.calls.filter((c) => c.method === "setAccountOrder").map((c) => c.args[0]);
const fire = (target, type, p) =>
  target.dispatchEvent(
    new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, button: 0, clientX: p.x, clientY: p.y }),
  );
const tick = () => new Promise((r) => setTimeout(r, 30));
const centre = (el, dy = 0.5) => {
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height * dy };
};
const problems = [];

async function drag(from, to, dy, marker) {
  const a = centre(from);
  const b = centre(to, dy);
  fire(from, "pointerdown", a);
  fire(document, "pointermove", { x: a.x + 6, y: a.y - 8 });
  await tick();
  if (!qa.q(".drag-ghost")) problems.push(`${marker}: no ghost`);
  fire(document, "pointermove", b);
  await tick();
  // Settings shows the place as a gap of a row's size (card ux-64); the rail and the pane as a line.
  const line = qa.q("[data-drop-gap]") !== null || qa.q("[class*='drop-before']") !== null;
  if (!line) problems.push(`${marker}: no drop place`);
  if (qa.q(".drop-target")) problems.push(`${marker}: file-drop overlay shown`);
  fire(document, "pointerup", b);
  await tick();
  if (qa.q(".drag-ghost")) problems.push(`${marker}: ghost left`);
}

if (location.search.includes("window=settings")) {
  const rows = await qa.wait(() => qa.all("[data-account-row]").length === 3 && qa.all("[data-account-row]"), "three account rows");
  if (qa.all("[draggable=true]").length) problems.push("an element is still HTML5 draggable");
  await drag(qa.q(".grip", rows[2]), rows[0], 0.1, "settings");
  await qa.wait(() => orders().length === 1, "the order saved");
  if (JSON.stringify(orders()[0]) !== "[4,1,2]") problems.push(`settings order ${JSON.stringify(orders())}`);
} else {
  const group = await qa.wait(() => qa.q("[role=group][aria-label=Accounts]"), "the rail icons");
  const icons = await qa.wait(() => qa.all("button", group).length === 3 && qa.all("button", group), "three icons");
  if (qa.all("[draggable=true]").length) problems.push("an element is still HTML5 draggable");
  await drag(icons[2], icons[0], 0.1, "rail");
  await qa.wait(() => orders().length === 1, "the rail order saved");
  if (JSON.stringify(orders()[0]) !== "[4,1,2]") problems.push(`rail order ${JSON.stringify(orders())}`);
  // A plain click still filters the pane (the press that does not move is not a drag).
  const again = qa.all("button", group);
  again[1].click();
  await tick();
  // The folder pane's account headers.
  await qa.wait(() => qa.all("#pane-folders [data-account]").length >= 1, "headers");
  qa.q("button", qa.q("nav.rail")).click();
  const headers = await qa.wait(() => qa.all("#pane-folders button.account").length === 3 && qa.all("#pane-folders button.account"), "three headers");
  await drag(headers[2], headers[0], 0.1, "pane");
  await qa.wait(() => orders().length === 2, "the pane order saved");
}
qa.note(JSON.stringify({ orders: orders(), problems }));
qa.expect(problems.length === 0, problems.join("; "));
return { orders: orders() };
