// Outlook for Mac keys of card ux-22 in the real WKWebView: Ctrl+5 sets a flag
// with no date, Ctrl+= opens the Follow up box with the reminder on, and the
// keys do nothing while the search box has the focus. The events are dispatched
// by the page (not native key presses), so the native menu bar is not involved.
qa.expect(/Mac/.test(navigator.platform), `platform ${navigator.platform}`);
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
await qa.wait(() => qa.q("button.row.active"), "the opened row");
const press = (key, init) =>
  window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }));
const kinds = () => window.__nomailerStub.calls.filter((c) => c.method === "setFollowUp").map((c) => c.args[1].kind);
press("5", { ctrlKey: true, code: "Digit5" });
await qa.wait(() => kinds().includes("noDate"), "the no-date flag");
press("=", { ctrlKey: true, code: "Equal" });
const box = await qa.wait(() => qa.q("[role=dialog]"), "the Follow up box");
qa.expect(box.querySelector("input[type=checkbox]").checked, "the reminder is on");
[...box.querySelectorAll("button")].find((b) => b.textContent.trim() === "Cancel").click();
await qa.wait(() => !qa.q("[role=dialog]"), "the box closed");
const search = qa.q("input[type=search]");
search.focus();
const before = kinds().length;
press("5", { ctrlKey: true, code: "Digit5", target: search });
search.dispatchEvent(new KeyboardEvent("keydown", { key: "5", ctrlKey: true, code: "Digit5", bubbles: true, cancelable: true }));
await new Promise((r) => setTimeout(r, 300));
qa.expect(kinds().length === before, "a key in the search box set a flag");
return { keys: "ok" };
