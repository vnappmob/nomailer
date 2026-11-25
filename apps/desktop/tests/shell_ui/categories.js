// A category from the context menu: a dot on the row, a chip in the reading pane (p4-14, p4-23).
const find = () => qa.all("button.row").find((b) => b.textContent.includes("Build report"));
const rowButton = await qa.wait(find, "Build report");
rowButton.click();
const rightClick = (el) => {
  const r = el.getBoundingClientRect();
  el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: r.x + 5, clientY: r.y + 5 }));
};
rightClick(find());
await qa.press("Categorize");
const box = (name) => qa.all("[role=menuitemcheckbox]").find((b) => qa.name(b) === name);
await qa.wait(() => box("Customers"), "Customers in the menu");
qa.expect(box("Customers").getAttribute("aria-checked") === "false", "Customers checked");
await qa.press("All categories…");
const dialog = await qa.waitDialog("Categories");
const field = await qa.wait(() => qa.all("input", dialog).find((i) => i.getAttribute("aria-label") === "Name of Project X"), "Project X");
qa.expect(field.value === "Project X", `field ${field.value}`);
await qa.press("Done", dialog);
await qa.wait(() => !qa.dialog("Categories"), "the dialog to close");
await qa.press("Categorize", qa.q("article.reader") || document);
const projectX = await qa.wait(() => box("Project X"), "Project X in the menu");
projectX.click();
await qa.wait(() => qa.calls("setCategory").length === 1, "setCategory");
const li = find().closest("li");
await qa.wait(() => li.querySelectorAll(".dots .dot").length === 1, "the dot on the row");
qa.expect(li.querySelector(".dots").getAttribute("title") === "Project X", `dots title ${li.querySelector(".dots").getAttribute("title")}`);
const chips = await qa.wait(() => qa.all("[role=list], ul").find((l) => l.getAttribute("aria-label") === "Categories" && /Project X/.test(l.textContent)), "the chip in the reading pane");
const chip = chips.querySelector("li") || chips.firstElementChild;
const style = getComputedStyle(chip);
// The chip and the dot carry a colour of the palette (styled by app.css under the app's policy).
const dot = li.querySelector(".dots .dot");
const dotColour = getComputedStyle(dot).backgroundColor;
qa.expect(dotColour !== "rgba(0, 0, 0, 0)" && dotColour !== "", `the dot has no colour (${dotColour})`);
return { setCategory: qa.calls("setCategory"), dotColour, chipBackground: style.backgroundColor };
