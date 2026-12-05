// Collapsing folders in a real WKWebView (card ux-69). The arrow is hit-tested at its centre, as a click
// would find it, then clicked; the name selects without toggling; Right and Left work on the focused
// folder; the choice is kept in localStorage; the unread count of a closed folder adds the subfolders'.
// Synthetic DOM events only: nothing reaches the screen.
const pane = await qa.wait(() => qa.q("#pane-folders ul.account-folders"), "the folder list");
const row = (id) => qa.q(`ul.account-folders [data-folder='${id}']`, pane);
const names = () => qa.all("[data-folder] .name", pane).map((e) => e.textContent);
const work = await qa.wait(() => row(10), "Work");
qa.expect(names().join() === "Inbox,Deleted Items,Work", `closed at first: ${names()}`);
qa.expect(work.getAttribute("aria-expanded") === "false", "Work is closed");
const count = () => qa.q(".count", work);
qa.expect(count() && count().textContent === "5", `combined unread ${count() && count().textContent}`);

// The arrow's centre is on the arrow, not on a covering element, and a click there toggles.
const arrow = qa.q(".ftw", work);
const r = arrow.getBoundingClientRect();
qa.expect(r.width >= 10 && r.height >= 10, `arrow size ${r.width}x${r.height}`);
const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
qa.expect(hit && (hit === arrow || arrow.contains(hit)), `the arrow is hit-testable, found ${hit && hit.className}`);
hit.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, composed: true, pointerId: 1, button: 0, clientX: r.left + 5, clientY: r.top + 5 }));
hit.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, cancelable: true, composed: true, pointerId: 1, button: 0, clientX: r.left + 5, clientY: r.top + 5 }));
hit.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, composed: true, clientX: r.left + 5, clientY: r.top + 5 }));
await qa.wait(() => names().join() === "Inbox,Deleted Items,Work,Alpha,Beta", `opened: ${names()}`);
qa.expect(row(10).getAttribute("aria-expanded") === "true", "Work reports open");
qa.expect(qa.q("[data-folder='1']", pane).classList.contains("active"), "the arrow did not select Work");
qa.expect(!qa.q(".count", row(10)), "an open folder shows no combined count");
qa.expect(JSON.parse(localStorage.getItem("nomailer.folderTree")) [10] === true, "the state is stored on this device");

// The name selects and leaves the folder open.
qa.q(".name", row(10)).click();
await qa.wait(() => row(10).classList.contains("active"), "Work selected");
qa.expect(names().includes("Alpha"), "still open after selecting");

// Keyboard on a focused folder: Left closes, Right opens, Right again moves to the first subfolder.
row(10).focus();
qa.key("ArrowLeft", {}, row(10));
await qa.wait(() => names().join() === "Inbox,Deleted Items,Work", "closed by Left");
qa.key("ArrowRight", {}, row(10));
await qa.wait(() => names().includes("Alpha"), "opened by Right");
qa.key("ArrowRight", {}, row(10));
await qa.wait(() => document.activeElement === row(11), "Right moved to Alpha");
qa.key("ArrowLeft", {}, row(11));
await qa.wait(() => document.activeElement === row(10), "Left moved to the parent");

// Closing a folder that holds the open one makes the closed folder the open one.
qa.q(".name", row(11)).click();
await qa.wait(() => row(11).classList.contains("active"), "Alpha selected");
qa.q(".ftw", row(10)).click();
await qa.wait(() => row(10).classList.contains("active") && !names().includes("Alpha"), "selection moved to the closed Work");
return { names: names() };
