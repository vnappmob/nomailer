// The calendar list of the event editor floats above the dialog in the
// shipped webview: under <body>, right edge on the box, 4 px below it, drawn
// on top, and Escape closes only the list (card ux-89). Run twice: with the
// system's scroll bars, and with scroll bars that take room (rel-08).
const named = (n) => qa.all("button").find((b) => qa.name(b).startsWith(n));
(await qa.wait(() => named("Calendar"), "the Calendar module")).click();
(await qa.wait(() => qa.all("button").find((b) => /^New event/.test(qa.name(b))), "New event")).click();
const dialog = await qa.wait(() => qa.q("[role=dialog]"), "the editor");
const box = await qa.wait(() => qa.all("button", dialog).find((b) => /^Calendar: /.test(qa.name(b))), "the calendar box");
qa.expect(/Team\s*·\s*Work/.test(box.textContent), `the box says "${box.textContent.trim()}"`);
box.click();
const pop = await qa.wait(() => qa.q("[role=listbox]"), "the list");
qa.expect(pop.parentElement === document.body, "the list is not under <body>");
await qa.wait(() => getComputedStyle(pop).visibility === "visible", "the list placed");
const b = box.getBoundingClientRect();
const p = pop.getBoundingClientRect();
qa.expect(Math.abs(p.right - b.right) <= 1, `right edge ${p.right} vs ${b.right} (list ${p.width} wide, scroll bar ${pop.offsetWidth - pop.clientWidth} px)`);
qa.expect(Math.abs(p.top - (b.bottom + 4)) <= 1 || Math.abs(p.bottom - (b.top - 4)) <= 1, `gap: list ${p.top}-${p.bottom}, box ${b.top}-${b.bottom}`);
qa.expect(p.top >= 0 && p.bottom <= window.innerHeight, "the list leaves the window");
const hit = document.elementFromPoint(p.left + p.width / 2, p.top + p.height / 2);
qa.expect(pop.contains(hit), "something is drawn over the list");
const labels = qa.all("[role=option]", pop).map((o) => qa.name(o));
qa.expect(labels.some((l) => /Team Used last/.test(l)), `labels: ${labels}`);
qa.expect(qa.all("[role=option]", pop).find((o) => /^Holidays/.test(qa.name(o))).disabled, "Holidays is not disabled");
document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
await qa.wait(() => !qa.q("[role=listbox]"), "the list closed");
qa.expect(qa.q("[role=dialog]") !== null, "Escape closed the editor too");
return { options: labels.length };
