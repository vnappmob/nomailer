// Card ux-46: in a conversation, the subject and every header field can be
// selected in the desktop window (where chrome has `user-select: none`), and
// a click on a header expands a collapsed message while a click that ends a
// drag, or a double click, does not. The init script sets the stub's
// synthetic conversation of six messages (the newest expanded). Events are
// dispatched with DOM calls; the harness never drives the screen, so a real
// mouse drag is not part of this check.
qa.expect("native" in document.documentElement.dataset, "the window is not marked data-native");
(await qa.wait(() => qa.q("button.row"), "a message row")).click();
const toggles = await qa.wait(() => qa.all(".thread .card .toggle").length === 6 && qa.all(".thread .card .toggle"), "six message toggles");
const cards = qa.all(".thread > .card");
await qa.wait(() => cards[5].querySelector(".recipients"), "the newest message's recipients");

const problems = [];
const results = {};
function selectable(name, el, expected) {
  if (!el) {
    problems.push(`${name}: missing`);
    return;
  }
  const style = getComputedStyle(el);
  const select = style.webkitUserSelect || style.userSelect;
  const selection = getSelection();
  selection.removeAllRanges();
  selection.selectAllChildren(el);
  const text = selection.toString();
  selection.removeAllRanges();
  results[name] = { select, selected: text.includes(expected) };
  if (select === "none") problems.push(`${name}: user-select none`);
  if (!text.includes(expected)) problems.push(`${name}: selection did not take "${expected}"`);
}
selectable("subject", qa.q("article.reader h2"), "Warehouse move timeline");
selectable("collapsed summary", cards[0].querySelector(".snippet"), "Message 1");
selectable("sender address", cards[5].querySelector(".addr"), "@example.test");
selectable("recipients", cards[5].querySelector(".recipients"), "pilot@example.test");
const date = cards[5].querySelector(".date");
qa.expect(!!date && date.textContent.trim() !== "", "the newest message has no date");
selectable("date", date, date.textContent.trim());

const expanded = (i) => toggles[i].getAttribute("aria-expanded");
function clickAt(el, { dx = 0, detail = 1 } = {}) {
  el.scrollIntoView({ block: "center" });
  const r = el.getBoundingClientRect();
  const x = r.left + Math.min(10, r.width / 2);
  const y = r.top + r.height / 2;
  el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: x, clientY: y, pointerType: "mouse", isPrimary: true }));
  // A drag ends where the pointer was released; the click goes to the element there.
  const end = (dx !== 0 && document.elementFromPoint(x + dx, y)) || el;
  end.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: x + dx, clientY: y, detail }));
}

// A drag across the collapsed line ends in a click: nothing toggles.
clickAt(cards[0].querySelector(".snippet"), { dx: 40 });
await qa.sleep(100);
results.dragKeepsCollapsed = expanded(0) === "false";
// A double click's second click: nothing toggles.
clickAt(cards[0].querySelector(".snippet"), { detail: 2 });
await qa.sleep(100);
results.doubleClickKeepsCollapsed = expanded(0) === "false";
// A plain click expands.
clickAt(cards[0].querySelector(".snippet"));
results.clickExpands = await qa.wait(() => expanded(0) === "true", "the first message expanded", 3000).catch(() => false);
// A click on an expanded header's text does not collapse it.
clickAt(cards[5].querySelector(".recipients"));
await qa.sleep(100);
results.textClickKeepsExpanded = expanded(5) === "true";
// The toggle keeps the focus across states.
toggles[5].focus();
toggles[5].click();
await qa.wait(() => expanded(5) === "false", "the newest message collapsed");
results.focusKept = document.activeElement === toggles[5];

for (const [k, v] of Object.entries(results)) if (v === false) problems.push(k);
qa.note(JSON.stringify(results));
qa.expect(problems.length === 0, problems.join("; "));
return results;
