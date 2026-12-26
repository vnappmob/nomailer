// The window of an Office file (card ux-142) in the shipped webview, under the app's own content
// security policy: the page draws on its canvas, keys and Find work, nothing is wider than the window.
const kind = document.title.split(".").pop();
await qa.wait(() => qa.q("footer.foot"), "the file shown");
await qa.wait(() => qa.all("canvas").length > 0, "a canvas");
const painted = (c) => {
  if (!c.width || !c.height) return 0;
  const { data } = c.getContext("2d").getImageData(0, 0, c.width, c.height);
  const seen = new Set();
  for (let i = 0; i < data.length; i += 4 * 97) seen.add((data[i] << 16) | (data[i + 1] << 8) | data[i + 2]);
  return seen.size;
};
await qa.wait(() => qa.all("canvas").some((c) => painted(c) > 3), "something drawn");
qa.expect(document.documentElement.scrollWidth <= window.innerWidth, "the page is wider than the window");
qa.expect(qa.q(".percent").textContent.trim() === "100%", `opens at ${qa.q(".percent").textContent}`);
const press = (key, more = {}) => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more }));
press("f", { metaKey: true });
const field = await qa.wait(() => qa.q("[role=search] input"), "the Find field");
await qa.wait(() => document.activeElement === field, "the focus in Find");
field.value = kind === "pptx" ? "move" : "delivery";
// As the recorded answers: one letter at a time.
const word = field.value;
for (let i = 1; i <= word.length; i++) {
  field.value = word.slice(0, i);
  field.dispatchEvent(new Event("input", { bubbles: true }));
  await new Promise((done) => setTimeout(done, 20));
}
const count = await qa.wait(() => /^1 of \d+$/.test(qa.q("[role=search] [role=status]").textContent) && qa.q("[role=search] [role=status]").textContent, "the first match");
press("Enter");
await qa.wait(() => /^2 of/.test(qa.q("[role=search] [role=status]").textContent), "the second match");
press("Escape");
await qa.wait(() => !qa.q("[role=search]"), "Find closed");
qa.expect(document.activeElement.closest("main"), "the focus is not back in the file");
return { kind, count, canvases: qa.all("canvas").length };
