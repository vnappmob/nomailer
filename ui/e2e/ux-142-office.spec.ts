import { expect, test, type Page } from "@playwright/test";

/**
 * The window of a Word, Excel or PowerPoint file (card ux-142, D120), with what a real reader
 * answered for the synthetic files of `e2e/office/` (written again with `e2e/office/record.mjs`).
 */
const SHEET = "warehouse-budget-2027.xlsx";
const DOC = "contract-draft-v3.docx";
const DECK = "q4-vendor-review.pptx";
const live = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env.NOMAILER_OFFICE_LIVE;

const said: string[] = [];
test.beforeEach(({ page }) => {
  said.length = 0;
  page.on("pageerror", (e) => said.push(e.message));
  page.on("console", (m) => m.type() === "error" && said.push(m.text()));
});
test.afterEach(() => expect(said, "errors of the page").toEqual([]));

async function open(page: Page, file: string, more: Record<string, string> = {}, size = { width: 1100, height: 720 }) {
  await page.setViewportSize(size);
  await page.goto(`/office.html?${new URLSearchParams({ file, ...more, ...(live ? { live } : {}) })}`);
}
const foot = (page: Page) => page.getByRole("contentinfo");
const percent = (page: Page) => page.getByRole("button", { name: /^Zoom \d+%/ });
const cell = (page: Page) => page.getByTestId("canvas-sheet-viewer").getByRole("textbox");
const asked = (page: Page) => page.evaluate(() => (window as unknown as { __office: { asked: string[] } }).__office.asked);
/** The middle of a cell of the first sheet: the headers, then column A of 201 px and the others of 95 px, rows of 20 px and the first of 25 px. */
async function at(page: Page, row: number, col: number) {
  const box = (await page.getByTestId("canvas-sheet-viewer").boundingBox())!;
  return { x: box.x + 37 + (col ? 201 + (col - 1) * 95 + 40 : 40), y: box.y + 20 + (row === 1 ? 12 : 25 + (row - 2) * 20 + 10) };
}
async function press(page: Page, row: number, col: number) {
  const { x, y } = await at(page, row, col);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.up();
}

test("a workbook: sheets, sums and the selected cell", async ({ page }) => {
  await open(page, SHEET);
  await expect(page).toHaveTitle(SHEET);
  const tabs = page.getByRole("tablist", { name: "Sheets" }).getByRole("tab");
  // The hidden sheet has no tab.
  await expect(tabs).toHaveText(["Summary", "Suppliers", "Delivery trips", "Rates"]);
  await expect(cell(page)).toHaveAccessibleName("A1, Warehouse budget 2027");
  await expect(foot(page)).not.toContainText("Sum:");

  const from = await at(page, 5, 1);
  const to = await at(page, 9, 3);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 4 });
  await page.mouse.up();
  await expect(foot(page)).toContainText("Average: 20,100");
  await expect(foot(page)).toContainText("Count: 15");
  await expect(foot(page)).toContainText("Sum: 301,500");

  await page.keyboard.press("ArrowDown");
  await expect(cell(page)).toHaveAccessibleName(/^D10, 30,600$/);
  await expect(foot(page)).not.toContainText("Sum:");

  for (const [i, first] of [
    [1, "A1, Supplier"],
    [2, "A1, Trip 1"],
    [3, /^A1, \w+/],
  ] as const) {
    await page.keyboard.press("Control+PageDown");
    await expect(tabs.nth(i)).toHaveAttribute("aria-selected", "true");
    await expect(cell(page)).toHaveAccessibleName(first);
    // Its charts and links are asked for after the cells.
    await page.waitForTimeout(200);
  }
  await page.keyboard.press("Control+PageUp");
  await page.keyboard.press("Control+PageUp");
  await tabs.nth(1).focus();
  await page.keyboard.press("End");
  await expect(tabs.nth(3)).toBeFocused();
  await expect(tabs.nth(3)).toHaveAttribute("aria-selected", "true");
});

test("links of cells: a web address opens, a suspicious one asks, a place in the file is shown", async ({ page }) => {
  await open(page, SHEET);
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await press(page, 19, 0);
  await expect.poll(() => asked(page)).toEqual(["link https://harbor.example/quote-2027"]);
  await expect(page.locator(".chip")).toContainText("harbor.example");

  await press(page, 20, 0);
  const warning = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(warning).toContainText("This link looks suspicious");
  // The keys of the window rest while it is open.
  await page.keyboard.press("ControlOrMeta+f");
  await expect(page.getByRole("search")).toHaveCount(0);
  await page.getByRole("button", { name: "Don't open" }).click();
  await expect(warning).toHaveCount(0);
  expect(await asked(page)).toHaveLength(1);
  // Return does what the click does.
  await expect(cell(page)).toHaveAccessibleName("A20, www.harbor.example, link");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Open anyway" }).click();
  await expect.poll(() => asked(page)).toContain("link https://elsewhere.example/login");

  await press(page, 21, 0);
  await expect(page.getByRole("tab", { name: "Rates" })).toHaveAttribute("aria-selected", "true");
  await expect(cell(page)).toHaveAccessibleName(/^B3, /);
});

test("a link on a cell without text asks before it opens", async ({ page }) => {
  await open(page, SHEET, { bare: "" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await page.waitForTimeout(200);
  await press(page, 19, 1);
  const warning = page.getByRole("alertdialog");
  await expect(warning).toContainText("https://harbor.example/other");
  await expect(warning.getByRole("listitem")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Don't open" })).toBeFocused();
  expect(await asked(page)).toEqual([]);
  await page.getByRole("button", { name: "Open anyway" }).click();
  await expect.poll(() => asked(page)).toEqual(["link https://harbor.example/other"]);
});

test("a link under a drawing asks before it opens, and one beside it does not", async ({ page }) => {
  await open(page, SHEET, { over: "120" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await page.waitForTimeout(200);
  await press(page, 19, 0);
  const warning = page.getByRole("alertdialog");
  await expect(warning).toContainText("https://harbor.example/quote-2027");
  await page.getByRole("button", { name: "Don't open" }).click();
  // With the keyboard too.
  await page.keyboard.press("Enter");
  await expect(warning).toBeVisible();
  expect(await asked(page)).toEqual([]);

  await open(page, SHEET, { over: "202" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await page.waitForTimeout(200);
  await press(page, 19, 0);
  await expect.poll(() => asked(page)).toEqual(["link https://harbor.example/quote-2027"]);
  await expect(warning).toHaveCount(0);
});

test("a link asks before it opens for as long as the drawings of its sheet are not known", async ({ page }) => {
  await open(page, SHEET, { late: "3000" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await page.waitForTimeout(200);
  await press(page, 19, 0);
  await expect(page.getByRole("alertdialog")).toContainText("https://harbor.example/quote-2027");
  await page.getByRole("button", { name: "Don't open" }).click();
  expect(await asked(page)).toEqual([]);

  await page.waitForTimeout(3200);
  await press(page, 19, 0);
  await expect.poll(() => asked(page)).toEqual(["link https://harbor.example/quote-2027"]);
});

test("a drawing that takes too much is ended, and the window says that the file is too large", async ({ page }) => {
  for (const file of [SHEET, DOC, DECK]) {
    await open(page, file);
    await expect(page.locator(".foot")).toBeVisible();
    // Any text of the page that is drawn; what a file has to hold for that is not the point here.
    const thrown = await page.evaluate(() => {
      const canvas = document.createElement("canvas").getContext("2d")!;
      const text = "word ".repeat(200);
      try {
        for (let n = 0; n < 1_000_000; n++) canvas.measureText(text);
        return "";
      } catch (e) {
        return String(e);
      }
    });
    expect(thrown).toContain("too much to draw");
    await expect(page.getByRole("alert")).toContainText("This file is too large to show here");
    await expect(page.locator("main canvas")).toHaveCount(0);
    // What was still waiting to be drawn ends the same way.
    expect(said.filter((e) => !e.includes("too much to draw"))).toEqual([]);
    said.length = 0;
  }
});

test("a link on a cell too large to look at asks before it opens, and a picture counts before it is there", async ({ page }) => {
  // Of the grid alone: no drawing is near the cell in the first, and the picture of the second never comes.
  await open(page, SHEET);
  const answers = await page.evaluate(async () => {
    const { covered } = await import(/* @vite-ignore */ `${"/office"}/covered.ts`);
    const geo = (merge: object | null, width: number) => ({
      headerW: 40, headerH: 20, mergeAt: () => merge,
      cols: { offset: (n: number) => n * width }, rows: { offset: (n: number) => n * 20 },
    });
    const list = (items: object[], images: object[] = []) => ({ width: 100, height: 20, fonts: [], images, items });
    const at = (col: number, items: object[], images?: object[]) => [{ from: { col, row: 0, dx: 0, dy: 0 }, width: 100, height: 20, list: list(items, images) }];
    const rect = { x: 0, y: 0, w: 100, h: 20 };
    const fill = [{ kind: "fillRect", rect, color: 0x000000ff }];
    const picture = [{ kind: "image", image: 0, dest: rect, crop: null }];
    const wide = { firstRow: 0, lastRow: 0, firstCol: 0, lastCol: 16_383 };
    return {
      wide: covered(geo(wide, 80), at(1, fill), 0, 0),
      wideWithout: covered(geo(wide, 80), [], 0, 0),
      over: covered(geo(null, 100), at(1, fill), 0, 1),
      beside: covered(geo(null, 100), at(1, fill), 0, 2),
      picture: covered(geo(null, 100), at(1, picture, [{}]), 0, 1),
      pictureBeside: covered(geo(null, 100), at(1, picture, [{}]), 0, 2),
    };
  });
  expect(answers).toEqual({ wide: true, wideWithout: false, over: true, beside: false, picture: true, pictureBeside: false });
});

test("a large sheet shows its first rows, then the rest as far as there is not too much of it", async ({ page }) => {
  const notice = page.getByText("Only the first part of this file is shown.");
  await open(page, SHEET, { head: "12" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await page.waitForTimeout(600);
  await page.keyboard.press("ControlOrMeta+End");
  await expect(cell(page)).toHaveAccessibleName(/^H21/);
  await expect(notice).toHaveCount(0);

  await open(page, SHEET, { head: "12", cut: "" });
  await expect(cell(page)).toHaveAccessibleName(/^A1/);
  await expect(notice).toBeVisible();
  await page.keyboard.press("ControlOrMeta+End");
  await expect(cell(page)).toHaveAccessibleName(/^H12/);
  said.length = 0;
  // The other sheets are whole, as far as they were read.
  await page.getByRole("tab", { name: "Rates" }).click();
  await expect(notice).toHaveCount(0, { timeout: 200 });
});

test("a document: pages, size and its text for screen readers", async ({ page }) => {
  await open(page, DOC, {}, { width: 900, height: 800 });
  await expect(foot(page).getByRole("status")).toHaveText("Page 1 of 4");
  await expect(foot(page)).toContainText("Page breaks may differ from Word.");
  await expect(percent(page)).toHaveText("100%");
  await expect(page.getByTestId("word-pages-viewer")).toHaveAccessibleName(`${DOC}, Page 1 of 4`);
  await expect(page.getByRole("heading", { name: "Delivery agreement (draft 3)" })).toHaveCount(1);
  await expect(page.locator("[data-reading]")).toContainText("Harbor Supplies provides delivery on working days");

  for (let i = 0; i < 6; i++) await page.keyboard.press("PageDown");
  await expect(foot(page).getByRole("status")).not.toHaveText("Page 1 of 4");

  await page.keyboard.press("ControlOrMeta+=");
  await expect(percent(page)).toHaveText("110%");
  await page.keyboard.press("ControlOrMeta+-");
  await page.keyboard.press("ControlOrMeta+-");
  await expect(percent(page)).toHaveText("90%");
  // A size the user chose stays when the window changes.
  await page.setViewportSize({ width: 600, height: 800 });
  await expect(percent(page)).toHaveText("90%");
  await page.keyboard.press("ControlOrMeta+0");
  await expect(percent(page)).not.toHaveText("90%");
  await page.setViewportSize({ width: 900, height: 800 });
  await expect(percent(page)).toHaveText("100%");
});

test("a presentation: the small slides, the keys and the text of the slide", async ({ page }) => {
  await open(page, DECK);
  const list = page.getByRole("listbox", { name: "Slides" });
  const slides = list.getByRole("option");
  await expect(slides).toHaveCount(5);
  await expect(foot(page).getByRole("status")).toHaveText("Slide 1 of 5");
  await expect(percent(page)).toHaveText("100%");
  await expect(foot(page)).toContainText("Layout may differ from PowerPoint.");
  await expect(slides.nth(0)).toHaveAttribute("aria-selected", "true");

  await slides.nth(1).click();
  await expect(slides.nth(1)).toHaveAttribute("aria-selected", "true");
  await expect(slides.nth(0)).toHaveAttribute("aria-selected", "false");
  await expect(page.locator("[data-reading]")).toContainText("What changed this quarter");
  await page.keyboard.press("ArrowDown");
  await expect(foot(page).getByRole("status")).toHaveText("Slide 3 of 5");
  await expect(slides.nth(2)).toBeFocused();
  await page.keyboard.press("End");
  await expect(foot(page).getByRole("status")).toHaveText("Slide 5 of 5");

  // The whole slide is in view, in the middle.
  const slide = (await page.getByTestId("slides-main").boundingBox())!;
  const body = (await page.getByTestId("slides-body").boundingBox())!;
  expect(slide.width).toBeLessThanOrEqual(body.width);
  expect(Math.abs(slide.y - body.y - (body.y + body.height - slide.y - slide.height))).toBeLessThanOrEqual(2);
});

test("a document with very many comments or matches, or a very large page, shows a part", async ({ page }) => {
  const notice = page.getByText("Only the first part of this file is shown");
  const cards = page.getByText(/^Comment \d+$/);
  await open(page, DOC, { comments: "20" });
  await expect(cards).toHaveCount(20);
  await expect(notice).toHaveCount(0);
  await open(page, DOC, { comments: "1500" });
  await expect(cards).toHaveCount(1000);
  await expect(notice).toBeVisible();
  // The document itself is whole.
  await expect(foot(page).getByRole("status")).toHaveText("Page 1 of 4");

  const found = page.getByRole("search").getByRole("status");
  for (const [words, count, last] of [["4000", "1 of 4000", "4000 of 4000"], ["6000", "1 of 5000+", "5000 of 5000+"]]) {
    await open(page, DOC, { words });
    await expect(percent(page)).toBeVisible();
    await page.keyboard.press("ControlOrMeta+f");
    await page.keyboard.type("zebra");
    await expect(found).toHaveText(count);
    await page.keyboard.press("Shift+Enter");
    await expect(found).toHaveText(last);
    await page.keyboard.press("Enter");
    await expect(found).toHaveText(count);
  }

  const larger = page.getByRole("button", { name: "Zoom in" });
  for (const [size, most] of [["842", "400%"], ["6000", "141%"]]) {
    await open(page, DOC, { page: size });
    await expect(percent(page)).toBeVisible();
    for (let i = 0; i < 25 && (await larger.isEnabled()); i++) await larger.click();
    await expect(percent(page)).toHaveText(most);
  }
});

for (const [file, query, count, second] of [
  [SHEET, "delivery", "1 of 2", "2 of 2"],
  [DOC, "delivery", "1 of 5", "2 of 5"],
  [DECK, "move", "1 of 2", "2 of 2"],
] as const)
  test(`Find in ${file}`, async ({ page }) => {
    await open(page, file);
    await expect(percent(page)).toBeVisible();
    await page.keyboard.press("ControlOrMeta+f");
    const field = page.getByRole("search").getByRole("textbox");
    await expect(field).toBeFocused();
    await page.keyboard.type(query);
    const found = page.getByRole("search").getByRole("status");
    await expect(found).toHaveText(count);
    await page.keyboard.press("Enter");
    await expect(found).toHaveText(second);
    await page.keyboard.press("Shift+Enter");
    await expect(found).toHaveText(count);
    await expect(field).toBeFocused();
    await field.fill("nowhere to be found");
    await expect(found).toHaveText("No matches");
    await expect(page.getByRole("button", { name: "Next match" })).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("search")).toHaveCount(0);
    // Escape closes only Find, and the file has the focus again.
    await expect(percent(page)).toBeVisible();
    expect(await page.evaluate(() => !!document.activeElement?.closest("main"))).toBe(true);
    expect(await asked(page)).toEqual([]);
  });

for (const [code, title, text, retry] of [
  ["password", "This file is password-protected", "NoMailer can’t open files with a password. Open it in your default app, or save it.", false],
  ["corrupt", "This file can’t be shown", "It may be damaged. Try your default app, or ask the sender to send it again.", false],
  ["unsupported", "This file can’t be shown", "It may be damaged. Try your default app, or ask the sender to send it again.", false],
  ["reader_stopped", "This file can’t be shown", "It may be damaged. Try your default app, or ask the sender to send it again.", false],
  ["too_large", "This file is too large to show here", "Open it in your default app, or save it.", false],
  ["memory", "This file is too large to show here", "Open it in your default app, or save it.", false],
  ["timeout", "Opening the file took too long", "Try again, or open it in your default app.", true],
] as const)
  test(`a file that does not open: ${code}`, async ({ page }) => {
    await open(page, DOC, { fails: code });
    const state = page.getByRole("alert");
    await expect(state.getByRole("heading")).toHaveText(title);
    await expect(state.locator("p")).toHaveText(text);
    // Nothing to find in or to zoom, and the two ways out stay.
    await expect(page.getByRole("button", { name: "Find" })).toHaveCount(0);
    await expect(foot(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Open in default app" })).toBeEnabled();
    await expect(page.getByRole("button", { name: "Save…" })).toBeEnabled();
    await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(retry ? 1 : 0);
    if (!retry) return;
    await page.evaluate(() => ((window as unknown as { __office: { say: { fails: null } } }).__office.say.fails = null));
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(foot(page)).toContainText("Page 1 of 4");
  });

for (const [file, method] of [
  [SHEET, "tabs"],
  [DOC, "wordLayout"],
  [DECK, "deckLayout"],
] as const)
  test(`a file whose content cannot be read: ${file}`, async ({ page }) => {
    await open(page, file, { failsAt: method });
    await expect(page.getByRole("alert")).toContainText("This file can’t be shown");
    await expect(foot(page)).toHaveCount(0);
  });

test("a page that cannot be drawn says so and the rest stays", async ({ page }) => {
  await open(page, DOC, { failsAt: "wordPage" });
  await expect(foot(page)).toContainText("Page 1 of 4");
  const text = () => page.evaluate(() => getComputedStyle(document.querySelector(".wpv-page")!, "::after").content);
  await expect.poll(text).toContain("could not be shown");
});

test("the loading text comes only for a file that takes a moment", async ({ page }) => {
  await open(page, DOC, { slow: "1500" });
  await expect(page.getByText("Opening the file…")).toBeVisible();
  await expect(page.getByRole("heading", { name: DOC })).toBeVisible();
  await expect(foot(page)).toContainText("Page 1 of 4");
  await expect(page.getByText("Opening the file…")).toHaveCount(0);
});

test("the notices of macros and of what is simplified", async ({ page }) => {
  await open(page, SHEET, { macros: "", simplified: "" });
  await expect(page.locator(".line")).toHaveText([
    "This file contains macros. They never run here, but may run if you open the file in another app.",
    "Some items are simplified here, such as charts, SmartArt or tracked changes. Open the file in your default app to see everything.",
  ]);
});

test("a file shown in part says so, and its foot gives no total", async ({ page }) => {
  const notice = "Only the first part of this file is shown. Open it in your default app to see everything.";
  for (const [file, place] of [[DECK, "Slide 1 of 5"], [DOC, "Page 1 of 4"]]) {
    await open(page, file, { cut: "" });
    await expect(page.locator(".line")).toHaveText([notice]);
    await expect(page.locator(".foot .place")).toHaveText(`${place}+`);
    await open(page, file);
    await expect(page.locator(".foot .place")).toHaveText(place);
    await expect(page.locator(".line")).toHaveCount(0);
  }
});

test("Save, the default app, and no app for the file", async ({ page }) => {
  await open(page, SHEET, { noApp: "" });
  await expect(cell(page)).toBeAttached();
  await page.keyboard.press("ControlOrMeta+s");
  await expect.poll(() => asked(page)).toEqual(["save"]);
  await page.getByRole("button", { name: "Open in default app" }).click();
  await expect(page.getByText("This computer has no app for Excel files (.xlsx).")).toBeVisible();
  await page.getByRole("dialog").or(page.getByRole("alertdialog")).getByRole("button", { name: "Save…" }).click();
  await expect.poll(() => asked(page)).toEqual(["save", "open", "save"]);
});

test("a narrow window", async ({ page }) => {
  const narrow = { width: 560, height: 640 };
  await open(page, SHEET, { name: "warehouse-budget-2027-with-supplier-rates-and-delivery-trips.xlsx" }, narrow);
  await expect(percent(page)).toHaveText("100%");
  await expect(page.getByRole("button", { name: "Open in default app" })).toHaveText("");
  await expect(page.getByRole("button", { name: "Open in default app" })).toHaveAttribute("title", "Open in default app");
  const from = await at(page, 5, 1);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 95, from.y + 40, { steps: 3 });
  await page.mouse.up();
  await expect(foot(page)).toContainText("Sum: ");
  await expect(foot(page)).not.toContainText("Average");
  await page.setViewportSize({ width: 480, height: 640 });
  await expect(page.getByRole("button", { name: "Scroll the sheets forward" })).toBeVisible();
  await page.keyboard.press("Control+PageDown");
  await page.keyboard.press("Control+PageDown");
  await page.keyboard.press("Control+PageDown");
  await expect(page.getByRole("tab", { name: "Rates" })).toBeInViewport({ ratio: 0.9 });

  await open(page, DOC, {}, narrow);
  await expect(foot(page).getByRole("status")).toHaveAttribute("title", "Page breaks may differ from Word.");
  await expect(foot(page)).not.toContainText("may differ");
  const sheetOfPaper = (await page.locator(".wpv-page").first().boundingBox())!;
  expect(sheetOfPaper.x).toBeGreaterThanOrEqual(20);
  expect(sheetOfPaper.x + sheetOfPaper.width).toBeLessThanOrEqual(540);

  await open(page, DECK, {}, narrow);
  await expect(percent(page)).toHaveText("100%");
  await expect(page.getByRole("listbox")).toHaveCount(0);
  // The column is back in a wide window, and the choice is not the user's to repeat.
  await page.setViewportSize({ width: 1100, height: 700 });
  await expect(page.getByRole("listbox").getByRole("option")).toHaveCount(5);
  for (const width of [1100, 560]) {
    await page.setViewportSize({ width, height: 640 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
  }
});

for (const file of [SHEET, DOC, DECK])
  test(`the Tab key goes through ${file} and out again`, async ({ page, browserName }) => {
    // Option+Tab: WebKit without full keyboard access leaves buttons out of Tab.
    const tab = browserName === "webkit" ? "Alt+Tab" : "Tab";
    await open(page, file);
    await expect(percent(page)).toBeVisible();
    await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest("main") || document.activeElement === document.body)).toBe(true);
    await page.getByRole("button", { name: "Find" }).focus();
    const stops: string[] = [];
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press(tab);
      stops.push(await page.evaluate(() => (document.activeElement!.closest("main") ? "file" : document.activeElement!.closest("footer") ? "foot" : "other")));
    }
    const zoom = ["foot", "foot", "foot"];
    expect(stops.slice(0, file === DOC ? 4 : 5)).toEqual({ [SHEET]: ["file", "foot", ...zoom], [DOC]: ["file", ...zoom], [DECK]: ["file", "file", ...zoom] }[file]);
    if (file === DECK) return;
    // The grid is only read: its field for typing takes nothing, and the system asks nothing about it.
    if (file === SHEET) await expect(page.locator(".canvas-cell-standby")).toHaveJSProperty("readOnly", true);
    await page.evaluate(() => document.querySelector<HTMLElement>(".canvas-cell-standby, main [tabindex='0']")!.focus());
    await page.keyboard.press(`Shift+${tab}`);
    await expect(page.getByRole("button", { name: "Find" })).toBeFocused();
  });
