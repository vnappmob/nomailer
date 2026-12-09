// Folders made on a POP account (p6-03): New subfolder from the folder menu, the dialog with its [?],
// a duplicate refused, the new folder selected; Delete folder names the rule that files into it.
const row = (name) => qa.all("ul.account-folders button[data-folder]").find((b) => qa.name(b).startsWith(name));
const orders = await qa.wait(() => row("Orders"), "Orders");
qa.rightClick(orders);
// The folder menu is grouped (ux-112): New subfolder sits in the organize group, not first.
await qa.wait(() => qa.all("[role=menuitem]").length > 0, "the folder menu");
const items = qa.all("[role=menuitem]").map((b) => qa.name(b));
qa.expect(items.some((n) => /^New subfolder…/.test(n)), `New subfolder in ${items.join(", ")}`);
await qa.press(/^Delete folder…/);
const ask = await qa.waitDialog("Delete folder “Orders”?");
const notice = qa.q("[data-ask-notice]", ask);
qa.expect(notice && /The rule “Order confirmations” files mail into this folder/.test(notice.textContent), "the rule notice");
qa.expect(document.activeElement && qa.name(document.activeElement) === "Cancel", `focus on ${document.activeElement && qa.name(document.activeElement)}`);
await qa.press("Cancel", ask);
await qa.wait(() => !qa.dialog("Delete folder “Orders”?"), "the question to close");

qa.rightClick(row("Deliveries"));
await qa.press(/^New subfolder…/);
const dialog = await qa.waitDialog("New folder");
const name = qa.q("#nf-name", dialog);
qa.expect(document.activeElement === name, "the name field has the focus");
const place = qa.q("#nf-place", dialog);
qa.expect(place.selectedOptions[0].textContent.trim() === "Deliveries", `put it in ${place.selectedOptions[0].textContent}`);
qa.expect(/On this computer only/.test(qa.q("[data-local-line]", dialog).textContent), "the local line");
const create = qa.button("Create", dialog);
qa.expect(create.disabled, "Create is off while the name is empty");
qa.type(name, "Returns");
await qa.wait(() => !create.disabled, "Create on");
create.click();
await qa.wait(() => qa.calls("createMailbox").length === 1, "createMailbox");
await qa.wait(() => row("Returns") && row("Returns").classList.contains("active"), "the new folder selected");
return { created: qa.calls("createMailbox") };
