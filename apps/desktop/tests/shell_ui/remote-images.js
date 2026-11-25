// Remote images (card ux-45, D52) in the real WKWebView under the app's
// policy: the notice offers its choices by default, Show images renders the
// message again with its http: image upgraded to https:, an image whose host
// does not resolve leaves one muted line without a button, and the message
// document carries its own no-referrer policy. Whether the https image
// actually arrives depends on the network; shell_ui.rs decides what to
// require. The clicks are DOM clicks (no screen is driven).
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const notice = await qa.wait(() => qa.q("p.notice.blocked"), "the blocked-content notice");
const choices = qa.all("button", notice).map((b) => qa.name(b));
await qa.press("Show images");
await qa.wait(() => !qa.q("p.notice.blocked"), "the notice to go");
// The frame's document is replaced; look it up afresh until the new one is there.
const current = () => qa.q("article.reader iframe.body")?.contentDocument;
const net = await qa
  .wait(() => current()?.querySelector("img[alt=Net][src^='https:']"), "the upgraded image", 10000)
  .catch((e) => {
    throw new Error(`${e.message}; body ${current()?.body?.innerHTML.slice(0, 400)}`);
  });
const doc = current();
const gone = doc.querySelector("img[alt=Gone]");
await qa.wait(() => net.complete && gone && gone.complete, "both images to finish", 20000);
const partial = await qa.wait(() => qa.q("p.partial"), "the muted line", 5000).catch(() => null);
return {
  choices,
  netSrc: net.getAttribute("src"),
  netWidth: net.naturalWidth,
  goneWidth: gone.naturalWidth,
  partial: partial ? partial.textContent.trim() : null,
  partialButtons: partial ? partial.querySelectorAll("button").length : -1,
  referrerMeta: !!doc.querySelector("meta[name=referrer][content=no-referrer]"),
  docReferrer: doc.referrer,
  loadedWithImages: qa.calls("loadMessage").some((a) => a[1] === true),
};
