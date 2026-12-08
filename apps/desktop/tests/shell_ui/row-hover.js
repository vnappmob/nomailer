// The hover highlight of message rows in a real WKWebView (card ux-108). The
// list works out the hovered row from pointer events and its layout instead
// of `:hover`, which WebKit leaves stale. A hidden window gets no real mouse,
// so the pointer events are dispatched as the DOM would deliver them; this
// proves the page-side state (one hovered row, none while dragging or after a
// drop on a folder, the hover following a scroll under a resting pointer)
// under the app's content security policy, not WebKit's own hover tracking.
const rows = await qa.wait(() => qa.all("button.row").length >= 4 && qa.all("button.row"), "message rows");
const folder = await qa.wait(() => qa.q("button[data-folder='6']"), "the Projects folder");
const point = (el) => {
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
};
const fire = (target, type, p, extra = {}) =>
  target.dispatchEvent(
    new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, button: 0, clientX: p.x, clientY: p.y, ...extra }),
  );
const tick = () => new Promise((r) => setTimeout(r, 30));
const hoverColour = (() => {
  const probe = document.createElement("div");
  probe.style.background = "var(--surface-hover)";
  qa.q(".viewport").append(probe);
  const c = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return c;
})();
const painted = () =>
  qa.all("button.row").filter((r) => r.classList.contains("hovered") || getComputedStyle(r).backgroundColor === hoverColour).map((r) => r.id);

const problems = [];
const seen = {};

// Over a row, then another.
fire(rows[1], "pointermove", point(rows[1]));
await tick();
seen.first = painted();
if (JSON.stringify(seen.first) !== JSON.stringify([rows[1].id])) problems.push(`over row 2: ${JSON.stringify(seen.first)}`);
fire(rows[3], "pointermove", point(rows[3]));
await tick();
seen.second = painted();
if (JSON.stringify(seen.second) !== JSON.stringify([rows[3].id])) problems.push(`over row 4: ${JSON.stringify(seen.second)}`);

// A drag of row 2 across row 4 onto the folder: no hover meanwhile, none after.
const a = point(rows[1]);
fire(rows[1], "pointermove", a);
fire(rows[1], "pointerdown", a, { buttons: 1 });
fire(document, "pointermove", { x: a.x + 10, y: a.y + 3 }, { buttons: 1 });
await tick();
fire(document, "pointermove", point(rows[3]), { buttons: 1 });
await tick();
seen.dragging = painted();
if (!qa.q(".drag-ghost")) problems.push("no drag ghost");
if (seen.dragging.length !== 0) problems.push(`while dragging: ${JSON.stringify(seen.dragging)}`);
const b = point(folder);
fire(document, "pointermove", b, { buttons: 1 });
await tick();
fire(document, "pointerup", b);
await tick();
seen.dropped = painted();
if (seen.dropped.length !== 0) problems.push(`after the drop: ${JSON.stringify(seen.dropped)}`);

// A resting pointer over the list, then the list scrolls under it by a script.
const now = qa.all("button.row");
const r = now[0];
const p = point(r);
fire(r, "pointermove", p);
await tick();
const viewport = qa.q(".viewport");
const room = viewport.scrollHeight - viewport.clientHeight;
seen.room = room;
if (room <= r.offsetHeight) problems.push(`the list cannot scroll (${room} px)`);
else {
  viewport.scrollTop += r.getBoundingClientRect().height + 3;
  await tick();
  await tick();
  const under = document.elementFromPoint(p.x, p.y)?.closest("li")?.querySelector("button.row")?.id ?? null;
  seen.scrolled = { painted: painted(), under };
  if (JSON.stringify(seen.scrolled.painted) !== JSON.stringify(under ? [under] : [])) problems.push(`after the scroll: ${JSON.stringify(seen.scrolled)}`);
}

qa.note(JSON.stringify(seen));
qa.expect(problems.length === 0, problems.join("; "));
return seen;
