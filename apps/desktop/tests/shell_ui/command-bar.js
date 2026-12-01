// The command bar (card ux-67): the Ribbon primary button is 40 px high, and a
// narrow window shows no horizontal scroll or clipped button while More holds
// the commands that left. The hidden window cannot be resized from the page,
// so the page's root is narrowed instead; the bar measures its own width.
const bar = await qa.wait(() => qa.q('[role=toolbar][aria-label="Mail commands"]'), "the Mail command bar");
const primary = await qa.wait(() => qa.q("button.primary", bar), "New message");
qa.expect(Math.round(primary.getBoundingClientRect().height) === 40, `primary height ${primary.getBoundingClientRect().height}`);
qa.expect(parseFloat(getComputedStyle(primary).fontSize) === 14, `primary font ${getComputedStyle(primary).fontSize}`);
const shown = () => qa.all("button", bar).filter((b) => b.offsetParent !== null);
const more = () => qa.q("button.more", bar);
const full = shown().length;
qa.expect(more() && !more().querySelector(".count"), "More has no count while everything fits");
for (const el of [document.documentElement, document.body]) {
  el.style.width = "620px";
  el.style.overflow = "hidden";
}
await qa.wait(() => more().querySelector(".count"), "More shows a count in a narrow window");
const box = bar.getBoundingClientRect();
const hidden = Number(more().querySelector(".count").textContent);
qa.expect(bar.scrollWidth <= bar.clientWidth, `the bar scrolls: ${bar.scrollWidth} > ${bar.clientWidth}`);
for (const b of shown()) {
  const r = b.getBoundingClientRect();
  qa.expect(r.right <= box.right + 0.5 && r.left >= box.left - 0.5, `${qa.name(b)} sticks out`);
}
qa.expect(shown().length < full, "commands left the bar");
more().click();
const menu = await qa.wait(() => qa.q('[role=menu][aria-label="More commands"]'), "the More menu");
const labels = qa.all("button .text", menu).map((e) => e.textContent.trim());
qa.expect(labels.length > hidden, `menu ${labels}`);
qa.expect(qa.all("button .glyph svg", menu).length === hidden, "each hidden command has an icon");
qa.expect(labels.slice(0, hidden).indexOf("Automatic replies") >= 0, `hidden commands first: ${labels}`);
qa.expect(qa.all("[role=separator]", menu).length === 1, "one separator before More's own items");
menu.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
for (const el of [document.documentElement, document.body]) {
  el.style.width = "";
  el.style.overflow = "";
}
await qa.wait(() => !qa.q(".count", bar), "More has no count again after widening");
return { full, hidden, labels: labels.length };
