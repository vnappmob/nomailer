// Attachment preview: text, picture and PDF.js in its worker (p4-22).
const dialog = (name) => qa.all("[role=dialog]").find((d) => d.getAttribute("aria-label") === name || qa.name(d).startsWith(name));
const open = async (file) => {
  await qa.press(`More actions for ${file}`);
  await qa.press("Preview");
  return qa.wait(() => dialog(file), `the preview of ${file}`);
};
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const text = await open("notes.txt");
const pre = await qa.wait(() => text.querySelector("pre"), "the text");
qa.expect(pre.textContent === "Synthetic notes\nSecond line", `text ${JSON.stringify(pre.textContent)}`);
await qa.press("Next attachment", text);
const picture = await qa.wait(() => dialog("chart.png"), "the picture's preview");
const img = await qa.wait(() => picture.querySelector("img"), "the picture");
await qa.wait(() => img.complete && img.naturalWidth === 1, `the picture to decode (${img.src.slice(0, 5)})`);
qa.expect(img.src.startsWith("blob:"), `picture source ${img.src.slice(0, 10)}`);
await qa.press("Close preview");
await qa.wait(() => !qa.q("[role=dialog]"), "the preview to close");
// PDF: drawn into a canvas by PDF.js, in its module worker, under the app's policy.
qa.note("text and picture done");
const pdf = await open("report.pdf");
const canvas = await qa.wait(() => pdf.querySelector("canvas.page"), "a PDF page canvas", 10000);
await qa.wait(
  () => canvas.getAttribute("data-drawn") === "1" || canvas.getAttribute("data-failed") !== null || pdf.querySelector(".error, [role=alert]"),
  "the PDF page to be drawn",
  20000,
);
const failed = canvas.getAttribute("data-failed");
const alert = pdf.querySelector(".error, [role=alert]");
qa.expect(failed === null && canvas.getAttribute("data-drawn") === "1", `PDF not drawn: ${failed} ${alert && alert.textContent}`);
// `data-drawn` is set when drawing starts; wait for pixels.
const stats = () => {
  const data = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height).data;
  let dark = 0;
  for (let i = 0; i < data.length; i += 4) if (data[i] < 200 && data[i + 3] > 0) dark++;
  return dark;
};
let dark = 0;
try {
  await qa.wait(() => (dark = stats()) > 0 || canvas.getAttribute("data-failed") !== null, "ink on the PDF page", 20000);
} catch (e) {
  const probe = document.createElement("canvas");
  probe.width = 4; probe.height = 4;
  const c = probe.getContext("2d");
  c.fillStyle = "#000"; c.fillRect(0, 0, 4, 4);
  const readback = c.getImageData(0, 0, 1, 1).data[0];
  const resources = performance.getEntriesByType("resource").map((r) => r.name.split("/").pop()).filter((n) => /pdf/.test(n));
  throw new Error(`the PDF page stays blank (readback of a black probe ${readback}; resources ${resources} (${canvas.width}x${canvas.height}; console ${JSON.stringify(qa.console)})`);
}
qa.expect(canvas.getAttribute("data-failed") === null, `PDF failed: ${canvas.getAttribute("data-failed")}`);
qa.note("pdf drawn");
await qa.press("Close preview");
qa.note("pdf closed");
await qa.sleep(300);
// HTML is not previewed.
await qa.press("More actions for page.html");
qa.expect(!qa.button("Preview"), "HTML offered for preview");
qa.expect(!!qa.button("Open"), "no Open for HTML");
return { canvas: [canvas.width, canvas.height], dark, nativeFrames: window.__qaFrames };
