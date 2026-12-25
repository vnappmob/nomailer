// The reading pane with a message document made by the core (p4-18, ux-11).
// A srcdoc frame inherits the policy of the page that holds it, so the
// app's own policy applies to the message on top of the message's (D48).
// WebKit reports no securitypolicyviolation for such frames, so what an
// https image meets is checked on the policies in shell_ui.rs instead.
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const doc = await qa.frame("article.reader iframe.body", "the message frame");
const frame = qa.q("article.reader iframe.body");
// The flags of the desktop app on macOS (D119), exactly.
qa.expect(frame.getAttribute("sandbox") === "allow-same-origin allow-top-navigation-to-custom-protocols", `sandbox ${frame.getAttribute("sandbox")}`);
const note = await qa.wait(() => doc.querySelector(".note"), "the styled paragraph");
const logo = doc.querySelector("img[alt=Logo]");
await qa.wait(() => logo && logo.complete, "the cid: picture to load");
const cell = doc.querySelector("td");
const banner = doc.querySelector("img[alt=Banner]");
const out = {
  color: doc.defaultView.getComputedStyle(note).color,
  cellBorder: cell && doc.defaultView.getComputedStyle(cell).borderTopColor,
  logoWidth: logo.naturalWidth,
  remoteSrc: banner ? banner.getAttribute("src") : null,
  scriptRan: doc.body.dataset.ran === "yes",
  notice: !!qa.q("p.notice.blocked"),
};
qa.note(JSON.stringify(out));
// Show images: the message opens again with its remote image allowed.
await qa.press("Show images");
await qa.wait(() => !qa.q("p.notice.blocked"), "the notice to go");
// The frame's document is read again on every poll: until the new srcdoc
// commits, the frame still holds the blocked one.
await qa.frame("article.reader iframe.body");
const current = () => qa.q("article.reader iframe.body").contentDocument;
await qa.wait(() => current().querySelector("img[alt=Banner][src^='https:']"), "the remote image", 15000);
const policy = current().querySelector("meta[http-equiv=Content-Security-Policy]").content;
out.policyAfter = policy;
qa.note(JSON.stringify(out));
const problems = [];
if (out.color !== "rgb(0, 51, 102)") problems.push(`the message's <style> is not applied (color ${out.color})`);
if (out.cellBorder !== "rgb(10, 20, 30)") problems.push(`table style not applied (${out.cellBorder})`);
if (out.logoWidth !== 1) problems.push(`the cid: picture did not decode (width ${out.logoWidth})`);
if (out.scriptRan) problems.push("a script in the message ran");
if (out.remoteSrc) problems.push(`the remote image kept its source while blocked: ${out.remoteSrc}`);
if (!out.notice) problems.push("no blocked-content notice");
if (!/img-src[^;]*https:/.test(policy)) problems.push(`policy after Show images: ${policy}`);
if (!qa.calls("loadMessage").some((a) => a[1] === true)) problems.push("loadMessage was not asked for images");
qa.expect(problems.length === 0, problems.join("; "));
return out;
