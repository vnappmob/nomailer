// The time grid keeps its lines and its layout through a drag on empty time
// and Escape (card ux-115). Each step is a function the Rust side calls,
// taking a WKWebView snapshot after it; a step returns what the page says
// about itself: where the day columns and day headers are, whether anything
// of the gesture is left, and the pixel rows the snapshot is compared on.
// A hidden window gets no real mouse, so the pointer events are dispatched
// as the DOM delivers them (as in drag-select.js).
const fire = (target, type, p, extra = {}) =>
  target.dispatchEvent(
    new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", button: 0, clientX: p.x, clientY: p.y, ...extra }),
  );
const settle = () => qa.sleep(150);
const HOUR = 48;
const columns = () => qa.all(".column");
const lefts = (els) => els.map((e) => Math.round(e.getBoundingClientRect().left * 10) / 10);
/** Client point in day column `day` (0 is Monday) at `hour`. */
const at = (day, hour) => {
  const box = qa.q(".columns").getBoundingClientRect();
  const w = box.width / columns().length;
  return { x: box.left + w * day + w / 2, y: box.top + hour * HOUR };
};
let start = null;
// Focus events the window itself received: on the GitHub runner the hidden
// window gets one when the title field takes the focus, which re-reads the
// calendar's settings (card rel-09).
let windowFocus = 0;
addEventListener("focus", (e) => {
  if (e.target === window) windowFocus++;
});
const rect = (el) => {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return [r.left, r.top, r.right, r.bottom].map(Math.round);
};
/** What the page shows around a point, for a failure message. */
const around = (p) => {
  const el = document.elementFromPoint(p.x, p.y);
  return JSON.stringify({
    at: [Math.round(p.x), Math.round(p.y)],
    under: el ? `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}` : null,
    columns: rect(qa.q(".columns")),
    scroller: rect(qa.q(".scroll")),
    scrollTop: qa.q(".scroll")?.scrollTop,
    newBlock: qa.all("[data-new-block]").length,
    quick: qa.all("[data-quick]").length,
    windowFocus,
    active: document.activeElement?.tagName.toLowerCase() ?? null,
  });
};

function state() {
  const scroll = qa.q(".scroll");
  const box = qa.q(".columns").getBoundingClientRect();
  const now = qa.q(".now");
  return {
    columns: lefts(columns()),
    heads: lefts(qa.all(".dayhead")),
    overflowX: scroll.scrollWidth - scroll.clientWidth,
    // The all-day row spans the day columns exactly.
    allDay: (() => {
      const r = qa.q(".allday-items").getBoundingClientRect();
      return Math.abs(r.left - box.left) <= 0.5 && Math.abs(r.width - box.width) <= 0.5;
    })(),
    left: box.left,
    right: Math.min(box.right, scroll.getBoundingClientRect().right),
    // Rows of the grid at 09:30, 13:30 and 14:15 (clear of the events at 10:00), in client pixels.
    rows: [9.5, 13.5, 14.25].map((h) => box.top + h * HOUR),
    nowAt: now ? now.getBoundingClientRect().top : null,
    leftovers: qa.all("[data-new-block], .drag-tip, .strip").length,
    captured: columns().some((c) => c.hasPointerCapture(1)),
    dpr: devicePixelRatio,
  };
}

window.__phase = {
  async open() {
    const named = (n) => qa.all("button").find((b) => qa.name(b).startsWith(n));
    (await qa.wait(() => named("Calendar"), "the Calendar module")).click();
    (await qa.wait(() => qa.button("Week"), "Week")).click();
    await qa.wait(() => columns().length === 7 && qa.q(".event.timed"), "the week with its event");
    await settle();
    return state();
  },
  /** Press on Thursday at 13:00 and drag to 14:30, without releasing. */
  async drag() {
    start = at(3, 13);
    fire(document.elementFromPoint(start.x, start.y), "pointerdown", start, { buttons: 1 });
    fire(document, "pointermove", { x: start.x, y: start.y + 8 }, { buttons: 1 });
    await settle();
    fire(document, "pointermove", { x: start.x, y: start.y + 1.5 * HOUR }, { buttons: 1 });
    await settle();
    qa.expect(qa.q("[data-new-block]") && qa.q(".drag-tip"), "no new block or label during the drag");
    return state();
  },
  /**
   * Release: the block waits for its title, with the strip under it, also
   * after the window regains the focus (which reads the calendar's settings
   * again, as returning from another app does; card rel-09).
   */
  async release() {
    const end = { x: start.x, y: start.y + 1.5 * HOUR };
    const before = around(end);
    fire(document, "pointerup", end);
    await settle();
    window.dispatchEvent(new Event("focus"));
    await settle();
    const input = await qa.wait(() => qa.q("[data-quick] input"), "the title field").catch((e) => {
      throw new Error(`${e.message}; before the release ${before}; now ${around(end)}`);
    });
    qa.expect(document.activeElement === input, "the title field has no focus");
    qa.expect(qa.q(".strip"), "no strip");
    return state();
  },
  /** Escape in the title field drops the block. */
  async escapeQuick() {
    qa.key("Escape", {}, qa.q("[data-quick] input"));
    await settle();
    return state();
  },
  /** Drag Tuesday to Thursday in the all-day row, release, and Escape in its title field. */
  async allDay() {
    const row = qa.q(".allday-items").getBoundingClientRect();
    const x = (day) => row.left + (row.width / 7) * (day + 0.5);
    const y = row.top + row.height / 2;
    fire(qa.q(".allday-items"), "pointerdown", { x: x(1), y }, { buttons: 1 });
    fire(document, "pointermove", { x: x(1) + 8, y }, { buttons: 1 });
    await settle();
    fire(document, "pointermove", { x: x(3), y }, { buttons: 1 });
    await settle();
    qa.expect(qa.q(".adnew") && qa.q(".drag-tip"), "no bar or label during the all-day drag");
    const during = state();
    fire(document, "pointerup", { x: x(3), y });
    await settle();
    const input = await qa.wait(() => qa.q("[data-quick] input"), "the all-day title field");
    const open = state();
    qa.key("Escape", {}, input);
    await settle();
    const after = state();
    const bad = [during, open, after].map((s) => JSON.stringify([s.columns, s.allDay])).filter((v) => v !== JSON.stringify([after.columns, true]));
    qa.expect(bad.length === 0, `the all-day row or columns moved: ${bad}`);
    return after;
  },
  /**
   * A click on Thursday at 11:30 selects the half hour with its hint, a right-click there opens
   * the menu of empty time, and Escape closes it with the slot kept (card ux-117): the hint and
   * the menu must leave the columns and their lines alone.
   */
  async select() {
    const before = state();
    const p = at(3, 11.6);
    const target = document.elementFromPoint(p.x, p.y);
    fire(target, "pointerdown", p, { buttons: 1 });
    fire(document, "pointerup", p);
    await settle();
    const slot = await qa.wait(() => qa.q("[data-slot]"), "the selected slot");
    qa.expect(slot.textContent.trim() === "Type to add an event", `the slot's hint is "${slot.textContent.trim()}"`);
    qa.expect(qa.calls("calendar.createEvent").length === 0, "a click created an event");
    target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: p.x, clientY: p.y }));
    await settle();
    const menu = await qa.wait(() => qa.q('[role="menu"]'), "the menu of empty time");
    qa.expect(qa.all('[role="menuitem"]', menu).length === 3, "the menu has not three rows");
    const open = state();
    qa.key("Escape", {}, document.activeElement || menu);
    await settle();
    qa.expect(!qa.q('[role="menu"]') && qa.q("[data-slot]"), "Escape did not close the menu and keep the slot");
    const after = state();
    const bad = [open, after].map((s) => JSON.stringify([s.columns, s.allDay])).filter((v) => v !== JSON.stringify([before.columns, true]));
    qa.expect(bad.length === 0, `the columns or the all-day row moved: ${bad}`);
    return after;
  },
  /** Move the event an hour down and press Escape before releasing. */
  async move() {
    const ev = qa.q(".event.timed");
    const r = ev.getBoundingClientRect();
    const p = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    fire(ev, "pointerdown", p, { buttons: 1 });
    fire(document, "pointermove", { x: p.x, y: p.y + 8 }, { buttons: 1 });
    await settle();
    fire(document, "pointermove", { x: p.x, y: p.y + HOUR }, { buttons: 1 });
    await settle();
    qa.expect(qa.q(".ghost") && qa.q(".drag-tip") && qa.q(".cursor.g-move"), "no ghost, label or move pointer during the move");
    const during = state();
    qa.key("Escape", {}, document.body);
    await settle();
    fire(document, "pointerup", { x: p.x, y: p.y + HOUR });
    await settle();
    qa.expect(!qa.q(".ghost, .cursor, .event.lifted"), "the move left a ghost, the pointer layer or a lifted block");
    qa.expect(qa.calls("calendar.updateEvent").length === 0 && qa.calls("calendar.moveEvent").length === 0, "Escape still moved the event");
    qa.expect(JSON.stringify(during.columns) === JSON.stringify(state().columns), "the columns moved during the move");
    return state();
  },
  /** Escape in the middle of a second drag cancels it; the button is released afterwards. */
  async escapeDrag() {
    const p = at(3, 13);
    fire(document.elementFromPoint(p.x, p.y), "pointerdown", p, { buttons: 1 });
    fire(document, "pointermove", { x: p.x, y: p.y + 8 }, { buttons: 1 });
    await settle();
    fire(document, "pointermove", { x: p.x, y: p.y + HOUR }, { buttons: 1 });
    await settle();
    qa.key("Escape", {}, document.body);
    await settle();
    const mid = state();
    fire(document, "pointerup", { x: p.x, y: p.y + HOUR });
    await settle();
    qa.expect(!qa.q("[data-quick]"), "a cancelled drag opened the title field");
    return { ...state(), capturedAfterEscape: mid.captured, leftoversAfterEscape: mid.leftovers };
  },
};
return true;
