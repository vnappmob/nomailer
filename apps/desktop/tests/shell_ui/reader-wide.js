// The reading pane with wide synthetic messages made by the core (ux-75):
// code copied from an editor (a `white-space: pre` block) wraps inside the
// pane, and a fixed-width table still wider than the pane scrolls sideways
// inside its own frame, which stays as tall as its message and passes a
// vertical wheel on (no vertical scroll, overscroll not contained). A
// synthetic wheel reaches no page in a hidden window, so the gesture itself
// is checked in Playwright's WebKit (ui/e2e/ux-75.spec.ts), not here.
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const doc = await qa.frame("article.reader iframe.body", "the message frame");
const frame = qa.q("article.reader iframe.body");
const code = await qa.wait(() => doc.querySelector("div[style*=\"white-space\"]"), "the pasted code");
const table = doc.querySelector("table");
const root = doc.documentElement;
const view = doc.defaultView;
await qa.wait(() => frame.offsetHeight >= root.offsetHeight && frame.offsetHeight > 200, "the frame to grow");
const s = view.getComputedStyle(root);
view.scrollTo(60, 0);
const out = {
  scrolling: frame.getAttribute("scrolling"),
  rootScroll: root.scrollWidth,
  rootClient: root.clientWidth,
  scrolledX: view.scrollX,
  overflow: `${s.overflowX} ${s.overflowY}`,
  overscroll: `${s.overscrollBehaviorX} ${s.overscrollBehaviorY}`,
  codeScroll: code.scrollWidth,
  codeClient: code.clientWidth,
  codeWhiteSpace: view.getComputedStyle(code).whiteSpaceCollapse,
  tableWidth: table.getBoundingClientRect().width,
  frameHeight: frame.offsetHeight,
  docHeight: root.offsetHeight,
};
view.scrollTo(0, 0);
qa.note(JSON.stringify(out));
const problems = [];
if (out.scrolling !== null) problems.push(`the frame has scrolling=${out.scrolling}`);
if (out.overflow !== "auto hidden") problems.push(`root overflow ${out.overflow}`);
if (out.overscroll !== "auto auto") problems.push(`root overscroll ${out.overscroll}`);
if (!(out.rootScroll > out.rootClient)) problems.push("the wide table does not make the document wider than the frame");
if (out.scrolledX !== 60) problems.push(`the document did not scroll sideways (scrollX ${out.scrolledX})`);
if (out.codeScroll > out.codeClient) problems.push(`the pasted code is wider than its block (${out.codeScroll} > ${out.codeClient})`);
if (out.codeWhiteSpace !== "preserve") problems.push(`the pasted code lost its spaces (${out.codeWhiteSpace})`);
if (Math.round(out.tableWidth) !== 1400) problems.push(`the table was squeezed to ${out.tableWidth}`);
if (out.frameHeight < out.docHeight) problems.push(`the frame (${out.frameHeight}) is shorter than its message (${out.docHeight})`);
qa.expect(problems.length === 0, problems.join("; "));
return out;
