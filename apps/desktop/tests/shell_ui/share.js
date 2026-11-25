// Share folder: the dialog finds a person in the directory, adds, changes
// and removes shares (p4-16).
const folder = await qa.wait(() => qa.q("[data-folder='6']"), "the Projects folder");
qa.rightClick(folder);
await qa.press("Share folder…");
const dialog = await qa.waitDialog("Share “Projects”");
const shared = await qa.wait(() => qa.all("[role=list], ul", dialog).find((l) => l.getAttribute("aria-label") === "Shared with"), "Shared with");
qa.expect(/Sam Example/.test(shared.textContent), `shared with: ${shared.textContent}`);
qa.type(qa.q("input[placeholder='Name or email address']", dialog), "rob");
const option = await qa.wait(() => qa.all("[role=option]").find((o) => /Robin Example/.test(o.textContent)), "Robin Example");
(option.querySelector("button") || option).click();
const select = (label) =>
  qa.all("select", dialog).find(
    (s) => s.getAttribute("aria-label") === label || (s.id && dialog.querySelector(`label[for='${s.id}']`)?.textContent.trim() === label),
  );
const permission = await qa.wait(() => select("Permission"), "the Permission select");
permission.value = "editor";
permission.dispatchEvent(new Event("change", { bubbles: true }));
await qa.press("Add", dialog);
await qa.wait(() => qa.calls("shareFolder").length === 1, "shareFolder");
const sam = await qa.wait(() => select("Permission for Sam Example"), "Sam's permission");
sam.value = "owner";
sam.dispatchEvent(new Event("change", { bubbles: true }));
await qa.press("Remove", dialog);
await qa.wait(() => qa.calls("shareFolder").length === 3, "three shareFolder calls");
const calls = JSON.stringify(qa.calls("shareFolder"));
qa.expect(calls === JSON.stringify([[6, "p2", "editor"], [6, "p3", "owner"], [6, "p3", null]]), `shareFolder ${calls}`);
(document.activeElement || document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
await qa.wait(() => !qa.dialog("Share “Projects”"), "the dialog to close");
return { calls };
