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
// The zoom applies inside the frame under the app's policy.
const doc = await qa.frame("iframe.body");
await qa.wait(() => doc.defaultView.getComputedStyle(doc.documentElement).zoom === "1.2", `the frame's zoom (${doc.defaultView.getComputedStyle(doc.documentElement).zoom})`);
press("0");
await qa.wait(() => !qa.q("iframe.body").getAttribute("srcdoc").includes("zoom:"), "zoom reset");
return { zoom: "ok" };
