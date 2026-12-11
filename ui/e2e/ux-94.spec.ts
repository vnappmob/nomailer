/**
 * Card ux-94 (D93), the composer's toolbar and editing at Outlook level,
 * against the stub bridge: the toolbar stays one row and moves groups into
 * More at 820 and 560 px, the paste options after a paste from Word, picture
 * size and alt text, the link dialog with Mod+K, and the new shortcuts. All
 * data is synthetic.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

interface Recorded {
  method: string;
  args: unknown[];
}

const MOD = process.platform === "darwin" ? "Meta" : "Control";

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** The last body the composer saved. */
async function savedBody(page: Page): Promise<string> {
  const saves = await argsOf(page, "saveDraft");
  const last = saves[saves.length - 1]?.[1] as { bodyHtml?: string } | undefined;
  return last?.bodyHtml ?? "";
}

async function openComposer(page: Page, width: number): Promise<Locator> {
  await page.setViewportSize({ width, height: 760 });
  await page.goto("/?window=composer&draft=100");
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  await expect(toolbar).toBeVisible();
  return toolbar;
}

/** The toolbar is one row: nothing wraps, nothing is cut off, nothing scrolls. */
async function expectOneRow(toolbar: Locator) {
  const layout = await toolbar.evaluate((el) => {
    const bar = el.getBoundingClientRect();
    const items = Array.from(el.children)
      .filter((c) => !c.classList.contains("hidden") && (c as HTMLElement).offsetParent !== null)
      .map((c) => c.getBoundingClientRect());
    return {
      tops: [...new Set(items.map((r) => Math.round(r.top + r.height / 2)))],
      overflow: Math.max(...items.map((r) => r.right)) - bar.right,
      scroll: el.scrollWidth - el.clientWidth,
    };
  });
  // All centred on one line (selects and buttons differ in height by a pixel or two).
  expect(Math.max(...layout.tops) - Math.min(...layout.tops)).toBeLessThanOrEqual(2);
  expect(layout.overflow).toBeLessThanOrEqual(0);
  expect(layout.scroll).toBeLessThanOrEqual(0);
}

async function moreMenu(page: Page, toolbar: Locator): Promise<Locator> {
  await toolbar.getByRole("button", { name: "More formatting" }).click();
  const menu = page.getByRole("menu", { name: "More formatting" });
  await expect(menu).toBeVisible();
  return menu;
}

test("820 px: every group is on the bar and More holds its own commands", async ({ page }) => {
  const toolbar = await openComposer(page, 820);
  for (const name of [
    "Undo", "Redo", "Bold", "Italic", "Underline", "Text colour", "Highlight", "Bulleted list", "Numbered list", "Align",
    "Insert link", "Insert a picture", "Insert a table", "Insert template", "Quick text", "Signature", "More formatting",
  ]) {
    await expect(toolbar.getByRole("button", { name, exact: true })).toBeVisible();
  }
  for (const name of ["Styles", "Font", "Font size"]) {
    await expect(toolbar.getByRole("combobox", { name, exact: true })).toBeVisible();
  }
  // Signature ▾ opens the Signature menu of card ux-96.
  await toolbar.getByRole("button", { name: "Signature", exact: true }).click();
  await expect(page.getByRole("menu", { name: "Signature" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu", { name: "Signature" })).toHaveCount(0);
  await expect(toolbar.getByRole("combobox", { name: "Font size" })).toHaveValue("11");
  // The chosen font and size fit between the box's padding, as the approved screen draws them (card ux-126).
  for (const name of ["Font", "Font size"]) {
    const room = await toolbar.getByRole("combobox", { name, exact: true }).evaluate((e) => {
      const s = e as HTMLSelectElement;
      const cs = getComputedStyle(s);
      const ctx = document.createElement("canvas").getContext("2d")!;
      ctx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
      const text = s.selectedOptions[0]?.text ?? "";
      const inner = s.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
      return { text, inner, needed: ctx.measureText(text).width };
    });
    expect(room.inner, `${name} "${room.text}"`).toBeGreaterThanOrEqual(room.needed);
  }
  await expectOneRow(toolbar);

  const menu = await moreMenu(page, toolbar);
  const labels = await menu.locator(":scope > li > button").allInnerTexts();
  expect(labels.map((l) => l.split("\n")[0]?.trim())).toEqual([
    "Strikethrough", "Clear formatting", "Format painter", "Decrease indent", "Increase indent", "Horizontal line", "Emoji",
    "Find", "Replace", "Word count", "Switch to plain text",
  ]);
  await expect(menu.locator("[role=separator]")).toHaveCount(4);

  // In a table the Table button joins the bar, which still fits.
  await page.keyboard.press("Escape");
  await page.locator(".ProseMirror").click();
  await toolbar.getByRole("button", { name: "Insert a table" }).click();
  await expect(toolbar.getByRole("button", { name: "Table", exact: true })).toBeVisible();
  await expect(toolbar.getByRole("button", { name: "Insert template" })).toBeVisible();
  await expectOneRow(toolbar);
});

test("Text colour and Highlight are Outlook's: the letter A and a highlighter over a bar in the last colour chosen (card ux-125)", async ({ page }) => {
  const toolbar = await openComposer(page, 820);
  const text = toolbar.getByRole("button", { name: "Text colour", exact: true });
  const highlight = toolbar.getByRole("button", { name: "Highlight", exact: true });
  await expect(text.locator(".letter")).toHaveText("A");
  await expect(highlight.locator("svg.icon")).toHaveCount(1);
  const bar = (b: Locator) => b.locator(".bar");
  // Outlook's defaults until a colour is chosen: Dark red and Yellow.
  await expect(bar(text)).toHaveAttribute("data-colour", "#c00000");
  await expect(bar(highlight)).toHaveAttribute("data-colour", "#ffff00");
  expect(await bar(text).evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgb(192, 0, 0)");
  // Quiet like Bold: no border or fill of its own.
  expect(await text.evaluate((el) => getComputedStyle(el).borderTopColor)).toBe("rgba(0, 0, 0, 0)");

  await page.locator(".ProseMirror").fill("Coloured text");
  await page.locator(".ProseMirror").press(`${MOD}+a`);
  await text.click();
  await toolbar.getByRole("button", { name: "Blue", exact: true }).click();
  await expect(bar(text)).toHaveAttribute("data-colour", "#0070c0");
  await highlight.click();
  await toolbar.getByRole("button", { name: "Turquoise", exact: true }).click();
  await expect(bar(highlight)).toHaveAttribute("data-colour", "#00ffff");
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("color: rgb(0, 112, 192)");
  // Automatic removes the colour from the text and keeps the bar, as in Outlook.
  await text.click();
  await toolbar.getByRole("button", { name: "Automatic", exact: true }).click();
  await expect(bar(text)).toHaveAttribute("data-colour", "#0070c0");
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).not.toContain("color: rgb(0, 112, 192)");
});

test("560 px: the insert group, the table and the styles move into More, in the bar's order", async ({ page }) => {
  const toolbar = await openComposer(page, 560);
  for (const name of ["Undo", "Redo", "Bold", "Align", "Insert link", "Insert a picture", "More formatting"]) {
    await expect(toolbar.getByRole("button", { name, exact: true })).toBeVisible();
  }
  for (const name of ["Insert a table", "Insert template", "Quick text", "Signature"]) {
    await expect(toolbar.getByRole("button", { name, exact: true })).toHaveCount(0);
  }
  await expect(toolbar.getByRole("combobox")).toHaveCount(0);
  await expectOneRow(toolbar);

  const editor = page.locator(".ProseMirror");
  await editor.fill("Agenda");
  const menu = await moreMenu(page, toolbar);
  const labels = (await menu.locator(":scope > li > button").allInnerTexts()).map((l) => l.split("\n")[0]?.trim());
  expect(labels).toEqual([
    "Styles", "Font", "Font size", "Strikethrough", "Clear formatting", "Format painter", "Decrease indent", "Increase indent",
    "Insert a table", "Horizontal line", "Emoji", "Insert template", "Quick text", "Signature", "Find", "Replace", "Word count", "Switch to plain text",
  ]);
  // Styles opens its submenu, with the current style checked.
  await menu.getByRole("menuitem", { name: "Styles" }).click();
  const styles = page.getByRole("menu", { name: "Styles" });
  await expect(styles.getByRole("menuitemradio", { name: "Normal" })).toHaveAttribute("aria-checked", "true");
  await styles.getByRole("menuitemradio", { name: "Heading 2" }).click();
  await expect(editor.locator("h2")).toHaveText("Agenda");
  // The keyboard reaches a submenu too: Right opens it, Left closes it.
  await moreMenu(page, toolbar);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("menu", { name: "Font", exact: true })).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("menu", { name: "Font", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  // More's Signature opens the same Signature menu.
  await (await moreMenu(page, toolbar)).getByRole("menuitem", { name: "Signature" }).click();
  await expect(page.getByRole("menu", { name: "Signature" })).toBeVisible();
  await page.keyboard.press("Escape");

  // Widening brings the groups back.
  await page.setViewportSize({ width: 900, height: 760 });
  await expect(toolbar.getByRole("button", { name: "Insert template" })).toBeVisible();
  await expect(toolbar.getByRole("combobox", { name: "Styles" })).toHaveValue("h2");
});

/** What Word for Mac puts on the clipboard, shortened. */
const WORD_HTML = `<html xmlns:o="urn:schemas-microsoft-com:office:office"><head><meta name=Generator content="Microsoft Word 16"><style><!-- p.MsoNormal {mso-style-parent:""} --></style></head><body>
<!--StartFragment--><p class=MsoNormal style='mso-margin-top-alt:auto'><span style='font-family:Georgia;color:#C00000;mso-bidi-font-size:11pt'>Delivery within <b>two working days</b>.<o:p></o:p></span></p><!--[if gte vml 1]><v:shape><v:imagedata src="file:///C:/clip_image001.png"/></v:shape><![endif]--><!--EndFragment--></body></html>`;

async function paste(page: Page, html: string, text: string) {
  await page.locator(".ProseMirror").evaluate(
    (el, data) => {
      const transfer = new DataTransfer();
      transfer.setData("text/html", data.html);
      transfer.setData("text/plain", data.text);
      const event = new Event("paste", { bubbles: true, cancelable: true });
      Object.defineProperty(event, "clipboardData", { value: transfer });
      el.dispatchEvent(event);
    },
    { html, text },
  );
}

test("a paste from Word is cleaned and offers Paste options", async ({ page }) => {
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.fill("Terms: ");
  await editor.press("End");
  await paste(page, WORD_HTML, "Delivery within two working days.");
  await expect(editor.locator("b, strong")).toHaveText("two working days");
  const html = await editor.innerHTML();
  for (const gone of ["mso-", "Mso", "o:p", "clip_image", "Generator"]) expect(html).not.toContain(gone);
  expect(html).toContain("font-family: Georgia");

  const button = page.getByRole("button", { name: "Paste options" });
  await expect(button).toBeVisible();
  await button.click();
  const options = page.getByRole("menu", { name: "Paste options" });
  await expect(options.getByRole("menuitemradio", { name: "Keep source formatting" })).toHaveAttribute("aria-checked", "true");
  await options.getByRole("menuitemradio", { name: "Match destination formatting" }).click();
  await expect(editor.locator("span[style]")).toHaveCount(0);
  await expect(editor.locator("b, strong")).toHaveText("two working days");

  await button.click();
  await options.getByRole("menuitemradio", { name: "Keep text only" }).click();
  await expect(editor.locator("b, strong")).toHaveCount(0);
  await expect(editor).toContainText("Delivery within two working days.");
  // One Undo step goes back to the previous choice.
  await page.keyboard.press(`${MOD}+z`);
  await expect(editor.locator("b, strong")).toHaveText("two working days");

  // Typing on removes the button; the saved body carries no Word markup.
  await page.keyboard.type(" Thanks.");
  await expect(button).toHaveCount(0);
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain("Thanks.");
  const body = await savedBody(page);
  expect(body).not.toContain("mso-");
  expect(body).not.toContain("class=");
});

test("Option+Shift+Cmd+V pastes text only, and a plain-text paste offers no options", async ({ page }) => {
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await editor.press(`${MOD}+Alt+Shift+KeyV`);
  await paste(page, WORD_HTML, "Delivery within two working days.");
  await expect(editor).toContainText("Delivery within two working days.");
  await expect(editor.locator("b, strong, span[style]")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Paste options" })).toHaveCount(0);
  await paste(page, "", " More.");
  await expect(editor).toContainText("More.");
  await expect(page.getByRole("button", { name: "Paste options" })).toHaveCount(0);
});

/** Pastes a synthetic 200 × 100 PNG drawn on a canvas. */
async function pastePicture(page: Page) {
  await page.locator(".ProseMirror").evaluate(async (el) => {
    const canvas = document.createElement("canvas");
    canvas.width = 200;
    canvas.height = 100;
    const ctx = canvas.getContext("2d");
    if (ctx) {
      ctx.fillStyle = "#336699";
      ctx.fillRect(0, 0, 200, 100);
    }
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
    if (!blob) throw new Error("no picture");
    const transfer = new DataTransfer();
    transfer.items.add(new File([blob], "wall.png", { type: "image/png" }));
    const event = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(event, "clipboardData", { value: transfer });
    el.dispatchEvent(event);
  });
}

test("a picture is resized with its handles and the Size menu, and gets alt text", async ({ page }) => {
  // Two autosaves are waited for.
  test.setTimeout(60_000);
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await pastePicture(page);
  const img = editor.locator(".nm-picture img");
  await expect(img).toHaveJSProperty("naturalWidth", 200);
  await img.click();
  await expect(editor.locator(".nm-picture.selected .nm-picture-handle")).toHaveCount(8);
  await expect(editor.locator(".nm-picture-size")).toHaveText("200 × 100 · 100%");

  const bar = page.getByRole("toolbar", { name: "Picture" });
  await bar.getByRole("button", { name: "Size" }).click();
  const sizes = page.getByRole("menu", { name: "Size" });
  await expect(sizes.getByRole("menuitemradio", { name: /Original size/ })).toHaveAttribute("aria-checked", "true");
  await sizes.getByRole("menuitemradio", { name: /Medium/ }).click();
  await expect(img).toHaveAttribute("width", "100");
  await expect(img).toHaveAttribute("height", "50");
  await expect(editor.locator(".nm-picture-size")).toHaveText("100 × 50 · 50%");

  // Dragging the lower right handle 50 px to the right keeps the proportions.
  const handle = editor.locator('.nm-picture-handle[data-handle="se"]');
  const box = await handle.boundingBox();
  if (!box) throw new Error("no handle");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 25, box.y + box.height / 2 + 5, { steps: 4 });
  await page.mouse.move(box.x + box.width / 2 + 50, box.y + box.height / 2 + 5, { steps: 4 });
  await page.mouse.up();
  await expect(img).toHaveAttribute("width", "150");
  await expect(img).toHaveAttribute("height", "75");

  await bar.getByRole("button", { name: "Alt text…" }).click();
  const dialog = page.getByRole("dialog", { name: "Alt text" });
  await dialog.getByRole("textbox", { name: "Description" }).fill("A blue test card");
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(img).toHaveAttribute("alt", "A blue test card");
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain('alt="A blue test card"');
  const body = await savedBody(page);
  expect(body).toContain('width="150"');
  expect(body).toContain('height="75"');

  // Decorative: an empty alt.
  await img.click();
  await bar.getByRole("button", { name: "Alt text…" }).click();
  await dialog.getByRole("checkbox", { name: "Mark as decorative" }).check();
  await expect(dialog.getByRole("textbox", { name: "Description" })).toBeDisabled();
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(img).toHaveAttribute("alt", "");
  await expect.poll(() => savedBody(page), { timeout: 10_000 }).toContain('alt=""');
});

test("Mod+K opens the link dialog, which inserts, edits and removes a link", async ({ page }) => {
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.fill("See the supplier portal");
  // Select "the supplier portal".
  await editor.press("End");
  for (let i = 0; i < "the supplier portal".length; i++) await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press(`${MOD}+k`);
  const dialog = page.getByRole("dialog", { name: "Insert link" });
  await expect(dialog.getByRole("textbox", { name: "Display as" })).toHaveValue("the supplier portal");
  await expect(dialog.getByRole("button", { name: "Remove link" })).toBeDisabled();
  const address = dialog.getByRole("textbox", { name: "Web address (URL)" });
  await expect(address).toBeFocused();
  await address.fill("ftp://files.example.test");
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(dialog.getByText("Enter a web address that starts with https://")).toBeVisible();
  await address.fill("portal.example.test/prices");
  await address.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(editor.locator('a[href="https://portal.example.test/prices"]')).toHaveText("the supplier portal");

  // With the cursor in the link: Edit link, both fields filled, Remove link enabled.
  await editor.locator("a").click();
  await page.keyboard.press(`${MOD}+k`);
  const edit = page.getByRole("dialog", { name: "Edit link" });
  await expect(edit.getByRole("textbox", { name: "Web address (URL)" })).toHaveValue("https://portal.example.test/prices");
  await edit.getByRole("textbox", { name: "Display as" }).fill("the price list");
  await edit.getByRole("button", { name: "OK" }).click();
  await expect(editor.locator("a")).toHaveText("the price list");
  await editor.locator("a").click();
  await page.keyboard.press(`${MOD}+k`);
  await page.getByRole("dialog", { name: "Edit link" }).getByRole("button", { name: "Remove link" }).click();
  await expect(editor.locator("a")).toHaveCount(0);
  await expect(editor).toContainText("See the price list");

  // Escape closes the dialog and leaves the composer open.
  await page.keyboard.press(`${MOD}+k`);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Insert link" })).toHaveCount(0);
  await expect(editor).toBeVisible();

  // Mod+K in a recipient field does not open it.
  await page.locator("#compose-to").focus();
  await page.keyboard.press(`${MOD}+k`);
  await expect(page.getByRole("dialog", { name: "Insert link" })).toHaveCount(0);
});

test("Shift+Mod+X strikes through and Mod+\\ clears the formatting", async ({ page }) => {
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.fill("Struck text");
  await editor.press(`${MOD}+a`);
  await page.keyboard.press(`Shift+${MOD}+KeyX`);
  await expect(editor.locator("s")).toHaveText("Struck text");
  await page.keyboard.press(`${MOD}+b`);
  await expect(editor.locator("strong")).toHaveText("Struck text");
  await page.keyboard.press(`${MOD}+Backslash`);
  await expect(editor.locator("s, strong")).toHaveCount(0);
  await expect(editor).toContainText("Struck text");
  // The tooltips and More's menu name the keys.
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  const menu = await moreMenu(page, toolbar);
  const mac = await page.evaluate(() => /Mac/.test(navigator.platform));
  await expect(menu.getByRole("menuitem", { name: "Strikethrough" })).toContainText(mac ? "⇧⌘X" : "Ctrl+Shift+X");
  await expect(menu.getByRole("menuitem", { name: "Clear formatting" })).toContainText(mac ? "⌘\\" : "Ctrl+\\");
});

/** The middle of a word of the editor's first paragraph, in page coordinates. */
async function wordAt(editor: Locator, word: string): Promise<{ x: number; y: number }> {
  return editor.evaluate((el, w) => {
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const i = n.textContent?.indexOf(w) ?? -1;
      if (i < 0) continue;
      const range = document.createRange();
      range.setStart(n, i + 1);
      range.setEnd(n, i + 2);
      const r = range.getBoundingClientRect();
      return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    }
    throw new Error(`no ${w}`);
  }, word);
}

test("Format painter copies formatting to the next selection", async ({ page }) => {
  await openComposer(page, 820);
  const editor = page.locator(".ProseMirror");
  await editor.click();
  await page.keyboard.press(`${MOD}+b`);
  await page.keyboard.type("Bold");
  await page.keyboard.press(`${MOD}+b`);
  await page.keyboard.type(" plain");
  await expect(editor.locator("strong")).toHaveText("Bold");
  // The cursor in the bold word, then the painter.
  const bold = await wordAt(editor, "Bold");
  await page.mouse.click(bold.x, bold.y);
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  const menu = await moreMenu(page, toolbar);
  await menu.getByRole("menuitem", { name: "Format painter" }).click();
  const note = page.getByText("Select text to apply the formatting. Press Escape to stop.");
  await expect(note).toBeVisible();
  // A double click selects "plain", which gets the formatting; the painter turns off.
  const plain = await wordAt(editor, "plain");
  await page.mouse.dblclick(plain.x, plain.y);
  await expect(editor.locator("strong")).toHaveCount(2);
  await expect(note).toHaveCount(0);
});

test("Emoji asks the shell for the system picker and names the key where there is none", async ({ page }) => {
  const toolbar = await openComposer(page, 820);
  await page.locator(".ProseMirror").click();
  const menu = await moreMenu(page, toolbar);
  await menu.getByRole("menuitem", { name: "Emoji" }).click();
  await expect.poll(async () => (await argsOf(page, "showCharacterPalette")).length).toBe(1);
  const mac = await page.evaluate(() => /Mac/.test(navigator.platform));
  await expect(page.getByText(mac ? "Press Control-Command-Space to open Emoji & Symbols." : /emoji/)).toBeVisible();
});
