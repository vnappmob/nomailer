// Text zoom of the message frame with Cmd+= and Cmd+0, remembered (p4-22).
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const frame = await qa.wait(() => qa.q("iframe.body"), "the message frame");
await qa.frame("iframe.body");
qa.expect(!frame.getAttribute("srcdoc").includes("zoom:"), "zoomed before any key");
const press = (key) => window.dispatchEvent(new KeyboardEvent("keydown", { key, metaKey: true, bubbles: true, cancelable: true }));
// The frame's document is read again on every poll: until a new srcdoc
// commits, the frame still holds the previous document.
const zoomOf = () => {
  const doc = qa.q("iframe.body").contentDocument;
  return doc && doc.documentElement && doc.defaultView.getComputedStyle(doc.documentElement).zoom;
};
const frameZoom = (value) =>
  qa.wait(() => zoomOf() === value, `the frame's zoom of ${value}`, 15000).catch((e) => {
    throw new Error(`${e.message} (last ${zoomOf()})`);
  });
// Each step waits for the frame to show the previous one, as a person would
// see it before pressing again; a slow runner can otherwise still be loading
// the first document when the second srcdoc arrives.
press("=");
await qa.wait(() => qa.q("iframe.body").getAttribute("srcdoc").includes("html{zoom:1.1}"), "zoom 110%");
await frameZoom("1.1");
press("=");
await qa.wait(() => qa.q("iframe.body").getAttribute("srcdoc").includes("html{zoom:1.2}"), "zoom 120%");
qa.expect(localStorage.getItem("textZoom") === "120", `stored ${localStorage.getItem("textZoom")}`);
// The zoom applies inside the frame under the app's policy.
await frameZoom("1.2");
press("0");
await qa.wait(() => !qa.q("iframe.body").getAttribute("srcdoc").includes("zoom:"), "zoom reset");
return { zoom: "ok" };
