// Text zoom of the message frame with Cmd+= and Cmd+0, remembered (p4-22).
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const frame = await qa.wait(() => qa.q("iframe.body"), "the message frame");
await qa.frame("iframe.body");
qa.expect(!frame.getAttribute("srcdoc").includes("zoom:"), "zoomed before any key");
const press = (key) => window.dispatchEvent(new KeyboardEvent("keydown", { key, metaKey: true, bubbles: true, cancelable: true }));
press("=");
await qa.wait(() => qa.q("iframe.body").getAttribute("srcdoc").includes("html{zoom:1.1}"), "zoom 110%");
press("=");
await qa.wait(() => qa.q("iframe.body").getAttribute("srcdoc").includes("html{zoom:1.2}"), "zoom 120%");
qa.expect(localStorage.getItem("textZoom") === "120", `stored ${localStorage.getItem("textZoom")}`);
// The zoom applies inside the frame under the app's policy. The frame's
// document is read again on every poll: until the new srcdoc commits, the
// frame still holds the previous document, which never reaches 1.2.
await qa.frame("iframe.body");
const zoomOf = () => {
  const doc = qa.q("iframe.body").contentDocument;
  return doc && doc.documentElement && doc.defaultView.getComputedStyle(doc.documentElement).zoom;
};
await qa.wait(() => zoomOf() === "1.2", "the frame's zoom of 1.2", 15000).catch((e) => {
  throw new Error(`${e.message} (last ${zoomOf()})`);
});
press("0");
await qa.wait(() => !qa.q("iframe.body").getAttribute("srcdoc").includes("zoom:"), "zoom reset");
return { zoom: "ok" };
