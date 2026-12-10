// The info strip at the foot of the Calendar and Contacts side panes spans the
// pane and sits on its bottom edge in both, ⓘ at the same place; its popover
// lives under <body> and nothing is drawn over it, the grid beside the
// Calendar pane included (card ux-122).
const strip = async (pane, info) => {
  const btn = await qa.wait(() => qa.all("[data-pane-info] button", pane).find((b) => qa.name(b).startsWith(info)), info);
  const p = pane.getBoundingClientRect();
  const f = btn.closest("[data-pane-info]").getBoundingClientRect();
  const i = btn.getBoundingClientRect();
  const sb = pane.offsetWidth - pane.clientWidth;
  return { btn, at: [f.left - p.left, p.right - f.right - sb, p.bottom - f.bottom, i.left - p.left, p.bottom - i.bottom].map(Math.round) };
};
const uncovered = async (btn, name) => {
  btn.click();
  const pop = await qa.wait(() => qa.dialog(name), name);
  qa.expect(pop.parentElement === document.body, `${name} is not under <body>`);
  await qa.wait(() => getComputedStyle(pop).visibility === "visible", `${name} placed`);
  const r = pop.getBoundingClientRect();
  qa.expect(r.left >= 0 && r.top >= 0 && r.right <= window.innerWidth && r.bottom <= window.innerHeight, `${name} leaves the window`);
  for (const [x, y] of [[r.left + 4, r.top + 4], [r.right - 4, r.top + 4], [r.right - 10, r.top + r.height / 2], [r.right - 4, r.bottom - 4]]) {
    qa.expect(pop.contains(document.elementFromPoint(x, y)), `something is drawn over ${name} at ${Math.round(x)},${Math.round(y)}`);
  }
  pop.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  await qa.wait(() => !qa.dialog(name), `${name} closed`);
};
await qa.press("Calendar");
const side = await qa.wait(() => qa.q("aside[aria-label=Calendars]"), "the Calendars pane");
const cal = await strip(side, "About calendars");
qa.expect(cal.at.slice(0, 3).every((v) => v === 0), `Calendar strip edges ${cal.at}`);
const header = qa.q("button.group", side);
qa.expect(getComputedStyle(header).justifyContent === "flex-start", "the account header is centred");
await uncovered(cal.btn, "About calendars");
await qa.press("Contacts");
const books = await qa.wait(() => qa.q("nav[aria-label='Address books']"), "the Address books pane");
const ct = await strip(books, "About address books");
qa.expect(ct.at.join() === cal.at.join(), `Contacts strip ${ct.at} vs Calendar ${cal.at}`);
await uncovered(ct.btn, "About address books");
return { strip: cal.at };
