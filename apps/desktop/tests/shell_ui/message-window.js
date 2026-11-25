// A message in a window of its own (p4-20): the reader with its frame.
const doc = await qa.frame("iframe.body", "the message frame");
await qa.wait(() => doc.body.textContent.trim().length > 0, "the message text");
const out = {
  title: qa.text("h1, h2").slice(0, 2),
  print: !!qa.button("Print"),
  loads: qa.calls("loadMessage").map((a) => a[0]),
};
qa.note(JSON.stringify(out));
qa.expect(out.loads.includes(11) || out.loads.includes("11"), `loadMessage ${JSON.stringify(out.loads)}`);
return out;
