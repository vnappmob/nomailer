// Addresses of a plain-text message open through the shell (ux-140, ux-141).
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const links = await qa.wait(() => {
  const found = qa.all("article.reader pre.body [role=link]");
  return found.length === 2 && found;
}, "the two links of the message");
const url = location.href;
for (const link of links) link.click();
await qa.wait(() => window.__nomailerStub.calls.filter((c) => c.method === "followFrameLink").length === 2, "both clicks handed over");
await qa.sleep(500);
qa.expect(location.href === url, `the window went to ${location.href}`);
return { links: links.map((l) => l.textContent) };
