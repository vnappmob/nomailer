// Double-click and Enter on a row ask the shell for a message window (p4-20).
const row = await qa.wait(() => qa.q("button.row"), "a message row");
row.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true }));
await qa.wait(() => qa.calls("openMessageWindow").length > 0, "openMessageWindow after a double-click");
const before = qa.calls("openMessageWindow").length;
row.focus();
row.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
await qa.wait(() => qa.calls("openMessageWindow").length === before + 1, "openMessageWindow after Enter");
return { opened: qa.calls("openMessageWindow").length };
