// Printing a message: the memo document in the print frame (p4-20).
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
await qa.frame("iframe.body", "the message frame");
await qa.press("Print");
await qa.wait(() => qa.calls("printPage").length === 1, "printPage");
const frame = await qa.wait(() => qa.q(".print-root iframe"), "the print frame");
qa.expect(frame.getAttribute("sandbox") === "allow-same-origin", `sandbox ${frame.getAttribute("sandbox")}`);
const doc = await qa.frame(".print-root iframe", "the print document");
const th = await qa.wait(() => doc.querySelector(".nm-memo th"), "the memo header");
const style = doc.defaultView.getComputedStyle(th);
const out = {
  height: frame.getBoundingClientRect().height,
  thAlign: style.textAlign,
  thColor: style.color,
  outOfSight: (() => {
    const r = qa.q(".print-root").getBoundingClientRect();
    return r.width === 0 || r.x + r.width <= 0;
  })(),
};
qa.note(JSON.stringify(out));
qa.expect(out.height > 100, `the print frame is not laid out (height ${out.height})`);
qa.expect(out.outOfSight, "the print frame is on screen");
qa.expect(out.thAlign === "right" && out.thColor === "rgb(68, 68, 68)", `the print style is not applied (th ${out.thAlign}, ${out.thColor})`);
return out;
