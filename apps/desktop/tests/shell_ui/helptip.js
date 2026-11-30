// A [?] in the folder pane's New folder dialog (p6-03): the tooltip opens in the top layer
// (the popover API, or the fixed fallback), wholly inside the window and on top of the dialog.
const row = (name) => qa.all("ul.account-folders button[data-folder]").find((b) => qa.name(b).startsWith(name));
qa.rightClick(await qa.wait(() => row("Orders"), "Orders"));
await qa.press(/^New subfolder…/);
const dialog = await qa.waitDialog("New folder");
const q = await qa.wait(() => qa.button("About folders on this computer", dialog), "the [?]");
q.click();
const tip = await qa.wait(() => {
  const t = qa.q("[role=tooltip]", dialog);
  return t && t.getClientRects().length > 0 && getComputedStyle(t).visibility === "visible" && t;
}, "the tooltip");
const popover = "showPopover" in HTMLElement.prototype;
qa.expect(!popover || tip.matches(":popover-open"), "the tooltip is not in the top layer");
const r = tip.getBoundingClientRect();
const vw = document.documentElement.clientWidth;
const vh = document.documentElement.clientHeight;
qa.expect(r.left >= 0 && r.top >= 0 && r.right <= vw && r.bottom <= vh, `tooltip outside the window ${JSON.stringify(r)}`);
const hits = [
  [r.left + 8, r.top + 8],
  [r.right - 8, r.top + 8],
  [r.left + 8, r.bottom - 8],
  [r.right - 8, r.bottom - 8],
].map(([x, y]) => tip.contains(document.elementFromPoint(x, y)));
qa.expect(hits.every(Boolean), `covered corners ${JSON.stringify(hits)}`);
qa.expect(/kept on this computer only/.test(tip.textContent), "the tooltip text");
return { popover, rect: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] };
