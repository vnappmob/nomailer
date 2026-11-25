// The rail (card ux-47, D53): Mail at the top, the account icons scroll in
// the middle, Calendar, Contacts and Settings stay whole at the bottom; an
// icon filters the folder pane on its account.
const rail = await qa.wait(() => qa.q("nav.rail"), "the rail");
const group = await qa.wait(() => qa.q("[role=group][aria-label=Accounts]", rail), "the account icons");
await qa.wait(() => qa.all("button", group).length === 20, "twenty icons");
const box = (el) => el.getBoundingClientRect();
const r = box(rail);
const named = (n) => qa.all("button", rail).find((b) => qa.name(b).endsWith(n));
for (const n of ["Mail", "Calendar", "Contacts", "Settings"]) {
  const b = box(named(n));
  qa.expect(b.top >= r.top - 1 && b.bottom <= r.bottom + 1, `${n} outside the rail: ${b.top}-${b.bottom} in ${r.top}-${r.bottom}`);
}
const order = ["Mail", "Calendar", "Contacts", "Settings"].map((n) => box(named(n)).top);
qa.expect(order.every((y, i) => i === 0 || y > order[i - 1]), `order ${order}`);
qa.expect(box(group).top > box(named("Mail")).bottom - 1, "icons under Mail");
qa.expect(box(group).bottom <= box(named("Calendar")).top + 1, "icons above Calendar");
qa.expect(group.scrollHeight > group.clientHeight, `no overflow: ${group.scrollHeight} <= ${group.clientHeight}`);
qa.expect(getComputedStyle(group).overflowY === "auto", `overflow ${getComputedStyle(group).overflowY}`);
qa.expect(Math.abs(box(named("Settings")).bottom - r.bottom) < 24, "Settings at the bottom");
qa.expect(document.scrollingElement.scrollHeight <= window.innerHeight + 1, "the page scrolls");
// The last icon, scrolled to, filters the folder pane on its account.
const last = qa.all("button", group)[19];
last.scrollIntoView({ block: "nearest" });
last.click();
await qa.wait(() => last.getAttribute("aria-current") === "page", "the icon chosen");
await qa.wait(() => {
  const ids = qa.all("#pane-folders [data-account]").map((e) => e.getAttribute("data-account"));
  return ids.length === 1 && ids[0] === "20";
}, "the folder pane on Account 20");
qa.expect(box(named("Calendar")).bottom <= r.bottom + 1, "Calendar pushed off");
named("Mail").click();
await qa.wait(() => qa.all("#pane-folders [data-account]").length === 20, "every account back");
return { icons: 20, scroll: group.scrollHeight - group.clientHeight };
