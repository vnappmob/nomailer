// The Directory view in Contacts: read-only, rooms left out, search (p4-21).
await qa.press("Contacts");
await qa.press("Directory");
const list = await qa.wait(() => qa.all("[role=listbox]").find((l) => l.getAttribute("aria-label") === "Directory entries" && /Avery Example/.test(l.textContent)), "the directory list");
qa.expect(/Sales team/.test(list.textContent), "Sales team missing");
qa.expect(!/Room B/.test(list.textContent), "a room is listed among people");
qa.expect(/Read-only\. Updated 5 minutes ago\./.test(document.body.textContent), "no read-only note");
qa.byText("Sales team", list).click();
await qa.wait(() => /The server sends to every member of this list\./.test(document.body.textContent), "the list's note");
const pane = qa.all("[role=region], section").find((r) => r.getAttribute("aria-label") === "Directory");
qa.expect(pane && !qa.all("button", pane).some((b) => /^(Edit|Delete)/.test(qa.name(b))), "edit or delete in the directory pane");
await qa.press("Refresh");
await qa.wait(() => qa.calls("refreshDirectory").length > 0, "refreshDirectory");
const search = qa.all("input").find((i) => i.getAttribute("aria-label") === "Search the directory");
qa.type(search, "plan");
await qa.wait(() => !/Sales team/.test(list.textContent) && /Avery Example/.test(list.textContent), "the search to narrow the list");
return { ok: true };
