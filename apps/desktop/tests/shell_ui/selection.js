// The text of a message can be selected and copied, whatever its kind: a
// delivery report (multipart/report), plain text only, and HTML with and
// without a style block. The UI's chrome is not selectable in a desktop
// window (`user-select: none` on the body, app.css); the message is.
// `window.__messages` and `window.__pick` come from the init script; each
// row opened shows the message `__pick` names.
const kinds = ["report", "plain", "styled", "bare"];
// Two rows in turn, so that each message is opened afresh.
const rows = await qa.wait(() => qa.all("button.row").length >= 2 && qa.all("button.row"), "message rows");
const results = {};
const problems = [];
for (const [i, kind] of kinds.entries()) {
  window.__pick = kind;
  const marker = window.__messages[kind].marker;
  rows[i % 2].click();
  const body = await qa.wait(
    () => {
      const el = qa.q("article.reader .body");
      if (!el) return null;
      if (el.tagName === "IFRAME") {
        const doc = el.contentDocument;
        return doc && doc.readyState === "complete" && doc.body && doc.body.textContent.includes(marker) && el;
      }
      return el.textContent.includes(marker) && el;
    },
    `the body of the ${kind} message`,
  );
  const framed = body.tagName === "IFRAME";
  const doc = framed ? body.contentDocument : document;
  const target = framed ? doc.body : body;
  const style = doc.defaultView.getComputedStyle(target);
  const select = style.webkitUserSelect || style.userSelect;
  // Nothing of the UI lies over the body where the pointer would start a drag.
  const r = body.getBoundingClientRect();
  const hit = document.elementFromPoint(r.left + Math.min(40, r.width / 2), r.top + Math.min(20, r.height / 2));
  const covered = !(hit === body || body.contains(hit));
  const selection = doc.getSelection();
  selection.removeAllRanges();
  selection.selectAllChildren(target);
  const selected = selection.toString();
  selection.removeAllRanges();
  results[kind] = { element: body.tagName.toLowerCase(), select, covered, selected: selected.includes(marker) };
  if (select === "none") problems.push(`${kind}: the body has user-select none`);
  if (covered) problems.push(`${kind}: ${hit && hit.tagName} lies over the body`);
  if (!selected.includes(marker)) problems.push(`${kind}: select all did not take the text`);
}
qa.note(JSON.stringify(results));
qa.expect(problems.length === 0, problems.join("; "));
return results;
