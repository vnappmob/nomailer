// Unit tests for the cleaning of pasted HTML and Keep text only (card ux-94, D9x).
// Run with `npm --prefix ui test`. All content is synthetic.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cleanPastedHtml, textParagraphs, withoutMsoStyles } from "../src/lib/pasteClean.ts";

/** The shape Word for Mac puts on the clipboard, shortened. */
const WORD = `<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word">
<head><meta charset="utf-8"><meta name=Generator content="Microsoft Word 16"><title>x</title>
<style><!-- p.MsoNormal {mso-style-parent:""; margin:0cm;} --></style>
<!--[if gte mso 9]><xml><w:WordDocument><w:View>Normal</w:View></w:WordDocument></xml><![endif]-->
</head><body lang=EN-US style='tab-interval:36.0pt'>
<!--StartFragment-->
<h3 class=MsoNormal style='mso-outline-level:3'><span style='font-family:"Calibri",sans-serif;mso-ascii-theme-font:minor-latin;color:#2F5496'>3. Delivery<o:p></o:p></span></h3>
<p class=MsoNormal><span style='font-family:Cambria'>Within <b>two working days</b>.<o:p>&nbsp;</o:p></span></p>
<p class=MsoListParagraph style='text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span style='mso-list:Ignore'>·<span>&nbsp;&nbsp;</span></span><![endif]>First item</p>
<p class=MsoListParagraph style='mso-list:l0 level1 lfo1'><!--[if !supportLists]--><span style='mso-list:Ignore'>·</span><!--[endif]-->Second item</p>
<!--[if gte vml 1]><v:shape id="Picture_1" type="#_x0000_t75"><v:imagedata src="file:///C:/Users/x/clip_image001.png" o:title=""/></v:shape><![endif]-->
<?xml:namespace prefix = st1 ns = "urn:schemas-microsoft-com:office:smarttags" /><st1:place>Harbor</st1:place>
<!--EndFragment-->
</body></html>`;

test("Word markup is removed and the text and formatting stay", () => {
  const out = cleanPastedHtml(WORD);
  for (const gone of ["<!--", "-->", "<![", "<o:p", "</o:p", "<w:", "<v:", "<st1:", "<?xml", "<style", "<meta", "<title", "<xml", "mso-", "class=", "MsoNormal", "clip_image001", "Generator"]) {
    assert.ok(!out.includes(gone), `still has ${gone}: ${out}`);
  }
  for (const kept of ["3. Delivery", "<b>two working days</b>", "First item", "Second item", "Harbor", "<h3", "color:#2F5496", "font-family:\"Calibri\",sans-serif", "text-indent:-18.0pt"]) {
    assert.ok(out.includes(kept), `lost ${kept}: ${out}`);
  }
  // The bullet of a Word list stays as text: lists are not rebuilt.
  assert.match(out, /·/);
});

test("a style attribute left empty is removed, and the quoting is kept", () => {
  assert.equal(cleanPastedHtml(`<p style="mso-margin-top-alt:auto">a</p>`), "<p>a</p>");
  assert.equal(cleanPastedHtml(`<span style='color:red;mso-bidi-font-size:11pt'>a</span>`), "<span style='color:red'>a</span>");
  assert.equal(cleanPastedHtml(`<span style=mso-spacerun:yes>a</span>`), "<span>a</span>");
});

test("HTML from a web page passes unchanged apart from classes and comments", () => {
  const web = `<p>Hello <a href="https://example.test/a">link</a> <strong>bold</strong></p><ul><li>One</li></ul><table><tr><td style="width: 40px">1</td></tr></table>`;
  assert.equal(cleanPastedHtml(web), web);
  assert.equal(cleanPastedHtml(`<p class="lead"><!-- note -->Text</p>`), "<p>Text</p>");
});

test("a conditional comment does not swallow content up to a later one", () => {
  const html = `<!--[if !supportLists]-->A<!--[endif]--><p>Kept</p><!--[if gte vml 1]><v:shape>hidden</v:shape><![endif]--><p>Also kept</p>`;
  assert.equal(cleanPastedHtml(html), "A<p>Kept</p><p>Also kept</p>");
});

test("mso declarations are found by name only", () => {
  assert.equal(withoutMsoStyles("color: red; MSO-ansi-language: EN-US ; font-size:11pt;"), "color: red; font-size:11pt");
  assert.equal(withoutMsoStyles("content: 'mso-x'"), "content: 'mso-x'");
});

test("Keep text only makes one paragraph per line", () => {
  assert.deepEqual(textParagraphs("One\r\n\r\nTwo\n"), [
    { type: "paragraph", content: [{ type: "text", text: "One" }] },
    { type: "paragraph" },
    { type: "paragraph", content: [{ type: "text", text: "Two" }] },
  ]);
});
