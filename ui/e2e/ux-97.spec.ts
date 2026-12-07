/**
 * Card ux-97 (D96), the composer's advanced features, against the stub
 * bridge: tables (the Table menu, merge, split, shading, borders, column
 * widths and Table properties), Find and Replace, Word count. All data is
 * synthetic.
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

async function openComposer(page: Page, width = 820): Promise<{ toolbar: Locator; editor: Locator }> {
  await page.setViewportSize({ width, height: 760 });
  await page.goto("/?window=composer&draft=100");
  const toolbar = page.getByRole("toolbar", { name: "Formatting" });
  await expect(toolbar).toBeVisible();
  return { toolbar, editor: page.locator(".ProseMirror") };
}

/** A 3 by 3 table with a header row, the cursor in its first cell. */
async function insertTable(page: Page, toolbar: Locator, editor: Locator) {
  await editor.click();
  await page.keyboard.press(`${MOD}+End`);
  await toolbar.getByRole("button", { name: "Insert a table" }).click();
  await expect(editor.locator("table tr")).toHaveCount(3);
}

async function tableMenu(page: Page, toolbar: Locator): Promise<Locator> {
  await toolbar.getByRole("button", { name: "Table", exact: true }).click();
  const menu = page.getByRole("menu", { name: "Table" });
  await expect(menu).toBeVisible();
  return menu;
}

test.describe("tables", () => {
  test("the Table menu has Outlook on the web's commands, also on a right click", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    const menu = await tableMenu(page, toolbar);
    const labels = (await menu.locator(":scope > li > button").allInnerTexts()).map((l) => l.split("\n")[0]?.trim());
    expect(labels).toEqual([
      "Insert row above", "Insert row below", "Insert column left", "Insert column right", "Merge cells", "Split cell…",
      "Cell shading", "Borders", "Distribute columns evenly", "Delete row", "Delete column", "Delete table", "Table properties…",
    ]);
    // One cell: nothing to merge.
    await expect(menu.getByRole("menuitem", { name: "Merge cells" })).toBeDisabled();
    await page.keyboard.press("Escape");

    await editor.locator("table td").first().click({ button: "right" });
    const context = page.getByRole("menu", { name: "Table" });
    await expect(context).toBeVisible();
    await context.getByRole("menuitem", { name: "Insert row above" }).click();
    await expect(editor.locator("table tr")).toHaveCount(4);
    await editor.locator("table td").first().click({ button: "right" });
    await page.getByRole("menu", { name: "Table" }).getByRole("menuitem", { name: "Insert column left" }).click();
    await expect(editor.locator("table tr").first().locator("th")).toHaveCount(4);
  });

  test("merge joins the text, split asks for columns and rows", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    await page.keyboard.type("2026");
    await page.keyboard.press("Tab");
    await page.keyboard.type("2027 quote");
    // A drag from the first cell into the second selects both cells.
    const heads = editor.locator("table tr").first().locator("th");
    const a = (await heads.nth(0).boundingBox())!;
    const b = (await heads.nth(1).boundingBox())!;
    await page.mouse.move(a.x + 8, a.y + a.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + 20, b.y + b.height / 2, { steps: 5 });
    await page.mouse.up();
    await expect(editor.locator(".selectedCell")).toHaveCount(2);
    let menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Merge cells" }).click();
    const merged = editor.locator("table tr").first().locator("th").first();
    await expect(merged).toHaveAttribute("colspan", "2");
    await expect(merged).toHaveText("2026 2027 quote");
    await expect(merged.locator("p")).toHaveCount(1);

    menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Split cell…" }).click();
    const dialog = page.getByRole("dialog", { name: "Split cell" });
    // A merged cell splits back into its own cells by default.
    await expect(dialog.getByLabel("Number of columns")).toHaveValue("2");
    await expect(dialog.getByLabel("Number of rows")).toHaveValue("1");
    await dialog.getByLabel("Number of columns").fill("3");
    await dialog.getByRole("button", { name: "OK" }).click();
    await expect(dialog).toHaveCount(0);
    const first = editor.locator("table tr").first().locator("th");
    await expect(first).toHaveCount(4);
    await expect(first.first()).toHaveText("2026 2027 quote");
    // One Undo takes the split back.
    await page.keyboard.press(`${MOD}+z`);
    await expect(editor.locator("table tr").first().locator("th").first()).toHaveAttribute("colspan", "2");
  });

  test("cell shading is a palette and the colour is saved on the cell", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    const menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Cell shading" }).click();
    const palette = page.getByRole("menu", { name: "Cell shading" });
    await expect(palette.getByRole("menuitemradio")).toHaveCount(30);
    await palette.getByRole("menuitemradio", { name: "Light blue, lighter 80%" }).click();
    await expect(editor.locator("table th").first()).toHaveCSS("background-color", "rgb(222, 235, 247)");
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).toMatch(/background-color: (#deebf7|rgb\(222, 235, 247\))/);

    const again = await tableMenu(page, toolbar);
    await again.getByRole("menuitem", { name: "Cell shading" }).click();
    await page.getByRole("menu", { name: "Cell shading" }).getByRole("menuitem", { name: "No colour" }).click();
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).not.toMatch(/background-color: (#deebf7|rgb\(222, 235, 247\))/);
  });

  test("borders: outside only, then none", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    let menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Borders" }).click();
    await page.getByRole("menu", { name: "Borders" }).getByRole("menuitemradio", { name: "Outside borders" }).click();
    await expect(editor.locator("table")).toHaveAttribute("border", "0");
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).toMatch(/<table[^>]*border: 1px solid (#a5a5a5|rgb\(165, 165, 165\))/);
    menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Borders" }).click();
    const borders = page.getByRole("menu", { name: "Borders" });
    await expect(borders.getByRole("menuitemradio", { name: "Outside borders" })).toHaveAttribute("aria-checked", "true");
    await borders.getByRole("menuitemradio", { name: "No borders" }).click();
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).not.toMatch(/<table[^>]*border: 1px/);
    expect(await savedBody(page)).toMatch(/<table border="0"/);
  });

  test("dragging a column border keeps the table's width and is one Undo", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    await page.keyboard.type("Item");
    const cells = editor.locator("table tr").first().locator("th");
    const before = await editor.locator("table").evaluate((t) => t.getBoundingClientRect().width);
    const box = (await cells.first().boundingBox())!;
    // Near the right edge of the first column the guide and its handle appear.
    await page.mouse.move(box.x + box.width - 2, box.y + box.height / 2);
    const handle = page.locator(".nm-col-handle");
    await expect(handle).toBeVisible();
    const h = (await handle.boundingBox())!;
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
    await page.mouse.down();
    await page.mouse.move(h.x + h.width / 2 + 40, h.y + h.height / 2, { steps: 4 });
    await expect(page.getByRole("status").filter({ hasText: /^Item \d+ px · Column 2 \d+ px$/ })).toBeVisible();
    await page.mouse.up();
    // The first column grew by the drag and the second gave the same width up.
    const cols = await editor.locator("table col").evaluateAll((els) => els.map((e) => parseInt((e as HTMLElement).style.width, 10)));
    // 40 px is more than the second column has: it stops at the 24 px minimum.
    expect(cols[1]).toBe(24);
    expect(cols[0]!).toBeGreaterThan(box.width + 10);
    const after = await editor.locator("table").evaluate((t) => t.getBoundingClientRect().width);
    expect(Math.abs(after - before)).toBeLessThanOrEqual(2);
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).toMatch(/<col style="width: \d+px;?">/);
    await page.keyboard.press(`${MOD}+z`);
    await expect(editor.locator("table col").first()).not.toHaveAttribute("style", /width/);
  });

  test("Table properties: fixed width, centred, wide padding and the header row", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await insertTable(page, toolbar, editor);
    const menu = await tableMenu(page, toolbar);
    await menu.getByRole("menuitem", { name: "Table properties…" }).click();
    const dialog = page.getByRole("dialog", { name: "Table properties" });
    await expect(dialog.getByRole("tab", { name: "Table" })).toHaveAttribute("aria-selected", "true");
    await dialog.getByRole("radio", { name: "Fixed" }).click();
    await dialog.getByLabel("Table width in pixels").fill("400");
    await dialog.getByRole("radio", { name: "Center" }).click();
    await dialog.getByRole("tab", { name: "Column and cell" }).click();
    await dialog.getByRole("radio", { name: "Wide" }).click();
    await dialog.getByRole("radio", { name: "Middle" }).click();
    await dialog.getByLabel("Repeat the first row's style (bold, shaded)").uncheck();
    await dialog.getByRole("button", { name: "OK" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(editor.locator("table")).toHaveAttribute("align", "center");
    await expect(editor.locator("table")).toHaveAttribute("cellpadding", "10");
    await expect(editor.locator("table th")).toHaveCount(0);
    await expect.poll(() => savedBody(page), { timeout: 10_000 }).toMatch(/<table[^>]*width: 400px/);
    const body = await savedBody(page);
    expect(body).toContain("margin-left: auto");
    expect(body).toContain("vertical-align: middle");
    // All of it is one step of Undo.
    await page.keyboard.press(`${MOD}+z`);
    await expect(editor.locator("table th")).toHaveCount(3);
    await expect(editor.locator("table")).not.toHaveAttribute("align", "center");
  });
});

test.describe("find and replace, word count", () => {
  test("Cmd+F finds every match, Aa and Whole words narrow it, Escape closes", async ({ page }) => {
    const { editor } = await openComposer(page);
    await editor.click();
    await page.keyboard.type("Delivery dates: the delivery is late. Redelivery after delivery.");
    await page.keyboard.press(`${MOD}+f`);
    const bar = page.getByRole("search", { name: "Find in message" });
    await expect(bar).toBeVisible();
    const field = bar.getByLabel("Find", { exact: true });
    await expect(field).toBeFocused();
    await field.fill("delivery");
    await expect(bar.getByText("1 of 4")).toBeVisible();
    await expect(editor.locator(".nm-find-match")).toHaveCount(4);
    await expect(editor.locator(".nm-find-current")).toHaveCount(1);
    await page.keyboard.press("Enter");
    await expect(bar.getByText("2 of 4")).toBeVisible();
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.press("Shift+Enter");
    await expect(bar.getByText("4 of 4")).toBeVisible();

    await bar.getByRole("button", { name: "Match case" }).click();
    await expect(bar.getByText(/of 3$/)).toBeVisible();
    await bar.getByRole("button", { name: "Whole words" }).click();
    await expect(bar.getByText(/of 2$/)).toBeVisible();
    await field.fill("parcel");
    await expect(bar.getByText("No results")).toBeVisible();

    await field.press("Escape");
    await expect(bar).toHaveCount(0);
    await expect(editor.locator(".nm-find-match")).toHaveCount(0);
  });

  test("Replace keeps the formatting, Replace all is one Undo", async ({ page }) => {
    const { editor } = await openComposer(page);
    await editor.click();
    await page.keyboard.press(`${MOD}+b`);
    await page.keyboard.type("Draft");
    await page.keyboard.press(`${MOD}+b`);
    await page.keyboard.type(" one, draft two, draft three.");
    await page.keyboard.press(`Alt+${MOD}+f`);
    const bar = page.getByRole("search", { name: "Find in message" });
    await expect(bar.getByLabel("Replace with")).toBeVisible();
    await bar.getByLabel("Find", { exact: true }).fill("draft");
    await expect(bar.getByText("1 of 3")).toBeVisible();
    await bar.getByLabel("Replace with").fill("version");
    await bar.getByRole("button", { name: "Replace", exact: true }).click();
    // The bold word stays bold, and its case is not copied.
    await expect(editor.locator("strong")).toHaveText("version");
    await expect(bar.getByText("1 of 2")).toBeVisible();
    await bar.getByRole("button", { name: "Replace all" }).click();
    await expect(bar.getByText("Replaced 2")).toBeVisible();
    await expect(editor.locator("p").first()).toHaveText("version one, version two, version three.");
    await editor.click();
    await page.keyboard.press(`${MOD}+z`);
    await expect(editor.locator("p").first()).toHaveText("version one, draft two, draft three.");
  });

  test("Find also searches the quoted original of a reply", async ({ page }) => {
    await page.goto("/");
    await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: /^Reply/ }).first().click();
    const editor = page.locator(".ProseMirror");
    await expect(editor.locator("hr")).toHaveCount(1);
    await page.keyboard.type("checks look fine");
    await page.keyboard.press(`${MOD}+f`);
    const bar = page.getByRole("search", { name: "Find in message" });
    await bar.getByLabel("Find", { exact: true }).fill("checks");
    // The search starts from the cursor, so the first match is the one in the original.
    await expect(bar.getByText("2 of 2")).toBeVisible();
    await expect(editor.locator(".nm-find-match")).toHaveCount(2);
    await expect(editor.locator(".nm-find-current")).toHaveText("checks");
    await expect(editor.locator("p", { hasText: "All checks passed." }).locator(".nm-find-current")).toHaveCount(1);
  });

  test("Word count leaves out the original unless asked", async ({ page }) => {
    await page.goto("/");
    await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: /^Reply/ }).first().click();
    const editor = page.locator(".ProseMirror");
    await expect(editor.locator("hr")).toHaveCount(1);
    await page.keyboard.type("Three short words");
    await page.getByRole("toolbar", { name: "Formatting" }).getByRole("button", { name: "More formatting" }).click();
    await page.getByRole("menuitem", { name: "Word count" }).click();
    const dialog = page.getByRole("dialog", { name: "Word count" });
    await expect(dialog).toBeVisible();
    const words = dialog.locator("dt:text-is('Words') + dd");
    await expect(words).toHaveText("3");
    await expect(dialog.locator("dt:text-is('Paragraphs') + dd")).toHaveText("1");
    await dialog.getByLabel("Include the original message").check();
    await expect(words).not.toHaveText("3");
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(dialog).toHaveCount(0);
  });
});

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

/** The fields of the last save. */
async function savedFields(page: Page): Promise<{ bodyHtml?: string; plainText?: boolean }> {
  const saves = await argsOf(page, "saveDraft");
  return (saves[saves.length - 1]?.[1] ?? {}) as { bodyHtml?: string; plainText?: boolean };
}

test.describe("plain text", () => {
  test("switching asks first, keeps the text as lines, attaches the pictures and cannot be undone", async ({ page }) => {
    const { toolbar, editor } = await openComposer(page);
    await editor.click();
    await page.keyboard.press(`${MOD}+b`);
    await page.keyboard.type("Numbers");
    await page.keyboard.press(`${MOD}+b`);
    await page.keyboard.type(" below.");
    await page.locator('input[type="file"][accept*="image/png"]').first().setInputFiles({ name: "chart.png", mimeType: "image/png", buffer: PNG });
    await expect(editor.locator("img").first()).toBeVisible();
    await insertTable(page, toolbar, editor);
    await page.keyboard.type("Item");
    await page.keyboard.press("Tab");
    await page.keyboard.type("2026");

    await toolbar.getByRole("button", { name: "More formatting" }).click();
    await page.getByRole("menuitem", { name: "Switch to plain text" }).click();
    const dialog = page.getByRole("alertdialog", { name: "Switch to plain text?" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await expect(dialog.locator("li")).toHaveText([
      "bold, colours, fonts and sizes",
      "1 table (its text is kept, one row per line)",
      "1 picture (attached to the message instead)",
    ]);
    // Cancel changes nothing.
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(editor.locator("table")).toHaveCount(1);

    await toolbar.getByRole("button", { name: "More formatting" }).click();
    await page.getByRole("menuitem", { name: "Switch to plain text" }).click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Switch to plain text" }).click();
    await expect(page.getByRole("alertdialog")).toHaveCount(0);

    // The compact bar.
    await expect(toolbar.getByText("Plain text", { exact: true })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "Switch to HTML" })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "Bold" })).toHaveCount(0);

    await expect(editor.locator("table, img, strong")).toHaveCount(0);
    const lines = await editor.locator("p").allInnerTexts();
    expect(lines.filter((l) => l.trim() !== "")).toEqual(["Numbers below.", "Item | 2026"]);
    await expect.poll(async () => (await argsOf(page, "attachImage")).length).toBe(1);
    expect((await argsOf(page, "attachImage"))[0]?.[1]).toBe("Picture 1.png");

    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => (await savedFields(page)).plainText).toBe(true);
    expect((await savedFields(page)).bodyHtml).toContain("<p>Item | 2026</p>");

    // Undo does not bring the formatting back.
    await page.keyboard.press(`${MOD}+z`);
    await expect(editor.locator("table, strong")).toHaveCount(0);

    // Bold and lists do nothing in plain text.
    await editor.locator("p", { hasText: "Item | 2026" }).click();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.press(`${MOD}+b`);
    await page.keyboard.type("- not a list");
    await expect(editor.locator("strong, ul")).toHaveCount(0);
    await expect(editor.locator("p").last()).toHaveText("- not a list");

    // Switch to HTML brings the formatting bar back; the text stays.
    await toolbar.getByRole("button", { name: "Switch to HTML" }).click();
    await expect(toolbar.getByRole("button", { name: "Bold" })).toBeVisible();
    await expect(editor.locator("p", { hasText: "Item | 2026" })).toHaveCount(1);
    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => (await savedFields(page)).plainText).toBeUndefined();
  });
});

test.describe("@mention", () => {
  test.beforeEach(async ({ page }) => {
    await page.addInitScript(() => {
      const s = (kind: string, name: string | null, email: string) => ({ kind, name, email, detail: null, members: [] });
      window.__nomailerStubOverrides = {
        suggestRecipients: (_account: unknown, query: string) =>
          String(query).toLowerCase().startsWith("ma")
            ? [
                s("list", "Marketing", "marketing@example.test"),
                s("group", "Managers", ""),
                s("directory", "Marta Ruiz", "marta.ruiz@example.test"),
                s("contact", "Mai Vo", "mai.vo@example.test"),
              ]
            : [],
      };
    });
  });

  test("@ and letters suggest people; Enter mentions and adds them to To, with Undo", async ({ page }) => {
    const { editor } = await openComposer(page);
    await editor.click();
    await page.keyboard.type("Shelving goes first. @ma");
    const list = page.getByRole("listbox", { name: "People to mention" });
    await expect(list).toBeVisible();
    await expect(list.getByRole("option")).toHaveText([/Mai Vo/, /Marta Ruiz/]);
    await expect(list.locator(".section")).toHaveText(["Contacts", "Directory"]);
    await expect(page.getByText("↩ to mention")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(list.getByRole("option", { name: /Marta Ruiz/ })).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Enter");
    await expect(list).toHaveCount(0);

    const link = editor.locator('a[href="mailto:mai.vo@example.test"]');
    await expect(link).toHaveText("@Mai Vo");
    await expect(link).toHaveClass(/mention/);
    await page.keyboard.type("can you bring the pallet jack?");
    await expect(editor.locator("p").first()).toHaveText("Shelving goes first. @Mai Vo can you bring the pallet jack?");
    const note = page.getByRole("status").filter({ hasText: "Mai Vo was added to To because you mentioned them." });
    await expect(note).toBeVisible();
    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => ((await savedFields(page)) as { to?: string }).to ?? "").toContain("Mai Vo <mai.vo@example.test>");

    await note.getByRole("button", { name: "Undo" }).click();
    await expect(note).toHaveCount(0);
    await editor.click();
    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => ((await savedFields(page)) as { to?: string }).to ?? "").not.toContain("mai.vo@example.test");
    // The mention stays in the text.
    await expect(link).toHaveText("@Mai Vo");
  });

  test("Escape keeps typing, and deleting a mention keeps the person in To", async ({ page }) => {
    const { editor } = await openComposer(page);
    await editor.click();
    await page.keyboard.type("@ma");
    const list = page.getByRole("listbox", { name: "People to mention" });
    await expect(list).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
    await page.keyboard.type("rket");
    await expect(list).toHaveCount(0);
    await expect(page.getByRole("dialog")).toHaveCount(0);

    await page.keyboard.press("Enter");
    await page.keyboard.type("@ma");
    await expect(list).toBeVisible();
    await list.getByRole("option", { name: /Marta Ruiz/ }).click();
    await expect(editor.locator('a[href="mailto:marta.ruiz@example.test"]')).toHaveText("@Marta Ruiz");
    await page.keyboard.press(`${MOD}+a`);
    await page.keyboard.press("Backspace");
    await expect(editor.locator("a")).toHaveCount(0);
    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => ((await savedFields(page)) as { to?: string }).to ?? "").toContain("marta.ruiz@example.test");
    // Groups and distribution lists are never offered.
    await page.keyboard.type("@ma");
    await expect(list).toBeVisible();
    await expect(list.getByText("Marketing")).toHaveCount(0);
    await expect(list.getByText("Managers")).toHaveCount(0);
  });
});

test.describe("sensitivity", () => {
  /** WCAG 2 contrast of two computed `rgb()` colours. */
  const contrast = (page: Page, fg: string, bg: string) =>
    page.evaluate(
      ([a, b]) => {
        const lum = (c: string) => {
          // `color-mix()` computes to `color(srgb r g b)` in 0 to 1, the rest to `rgb()`.
          const scale = c.startsWith("color(") ? 1 : 255;
          const [r, g, bl] = (c.replace(/^color\(srgb/, "").match(/[\d.]+/g) ?? []).slice(0, 3).map((v) => {
            const s = Number(v) / scale;
            return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
          });
          return 0.2126 * r! + 0.7152 * g! + 0.0722 * bl!;
        };
        const [hi, lo] = [lum(a!), lum(b!)].sort((x, y) => y - x);
        return (hi! + 0.05) / (lo! + 0.05);
      },
      [fg, bg],
    );

  for (const [level, name] of [
    ["personal", "Personal"],
    ["private", "Private"],
    ["confidential", "Confidential"],
  ] as const) {
    test(`the reading pane says "Please treat this as ${name}." above the other notices`, async ({ page }) => {
      await page.addInitScript((l) => {
        window.__nomailerStubSensitivity = l;
      }, level);
      await page.goto("/");
      await page.locator("button.row").first().click();
      const bar = page.getByRole("note", { name: `Sensitivity: ${name}` });
      await expect(bar).toBeVisible();
      await expect(bar).toContainText(`Please treat this as ${name}.`);
      const style = await bar.evaluate((el) => {
        const s = getComputedStyle(el);
        return { color: s.color, background: s.backgroundColor, borderTop: s.borderTopWidth, borderLeft: s.borderLeftWidth, radius: s.borderTopLeftRadius };
      });
      expect(style).toMatchObject({ borderTop: "0px", borderLeft: "4px", radius: "0px" });
      const ratio = await contrast(page, style.color, style.background);
      console.log(`sensitivity ${level}: ${style.color} on ${style.background}: ${ratio.toFixed(2)}:1`);
      expect(ratio).toBeGreaterThanOrEqual(4.5);
      // Nothing is enforced: forwarding stays offered.
      await expect(page.getByRole("button", { name: /^Forward$/ }).first()).toBeEnabled();
    });
  }

  test("a message without the field shows no bar", async ({ page }) => {
    await page.goto("/");
    await page.locator("button.row").first().click();
    await expect(page.locator("article.reader iframe.body")).toBeVisible();
    await expect(page.getByTestId("sensitivity-bar")).toHaveCount(0);
  });

  test("Options has Sensitivity under Importance; closed, it shows a pill; the draft keeps it", async ({ page }) => {
    await openComposer(page);
    await page.locator("details.options summary").click();
    const select = page.getByLabel("Sensitivity", { exact: true });
    await expect(select).toHaveValue("normal");
    const labels = await page.locator("details.options .option > label").allInnerTexts();
    expect(labels.slice(0, 2)).toEqual(["Importance", "Sensitivity"]);
    await select.selectOption("confidential");
    await expect(page.getByText("Recipients see “Please treat this as Confidential.”")).toBeVisible();
    await page.locator("details.options summary").click();
    const pill = page.getByTestId("sensitivity-pill");
    await expect(pill).toHaveText("Confidential");
    await page.keyboard.press(`${MOD}+s`);
    await expect.poll(async () => ((await savedFields(page)) as { sensitivity?: string }).sensitivity).toBe("confidential");
    // Normal again: the pill goes.
    await page.locator("details.options summary").click();
    await select.selectOption("normal");
    await page.locator("details.options summary").click();
    await expect(pill).toHaveCount(0);
  });

  test("a reply starts with the original's level", async ({ page }) => {
    await page.addInitScript(() => {
      window.__nomailerStubSensitivity = "private";
    });
    await page.goto("/");
    await page.locator("button.row").first().click();
    await page.getByRole("button", { name: /^Reply$/ }).first().click();
    const composer = page.locator("section.composer");
    await expect(composer).toBeVisible();
    await expect(composer.getByTestId("sensitivity-pill")).toHaveText("Private");
  });
});
