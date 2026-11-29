/**
 * Card ux-09: the window chrome (title bar and command bar) is the same in
 * Mail, Calendar and Contacts ("Window chrome" in docs/06-design-system.md),
 * at several window widths, in both forms of the command bar and both
 * densities. The macOS window buttons over the title bar are checked by the
 * shell checks (apps/desktop/tests/shell.rs).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Box = { x: number; y: number; width: number; height: number };
type Chrome = { titlebar: Box; search: Box; actions: Box[]; bar: Box; primary: Box; firstCommand: Box; primaryLabel: string };

async function chrome(page: Page): Promise<Chrome> {
  return page.evaluate(() => {
    const box = (el: Element | null | undefined): Box => {
      if (!el) throw new Error("element missing");
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height };
    };
    const bar = document.querySelector('.work [role="toolbar"][aria-label$="commands"]');
    const buttons = [...(bar?.querySelectorAll("button") ?? [])];
    return {
      titlebar: box(document.querySelector(".titlebar")),
      search: box(document.querySelector(".titlebar .search input")),
      actions: [...document.querySelectorAll(".titlebar .title-actions button")].map((b) => box(b)),
      bar: box(bar),
      primary: box(buttons[0]),
      firstCommand: box(buttons[1]),
      primaryLabel: buttons[0]?.textContent?.trim() ?? "",
    };
  });
}

/** The chrome of each module, opened from the rail. */
async function everyModule(page: Page): Promise<Record<string, Chrome>> {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  const out: Record<string, Chrome> = { mail: await chrome(page) };
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await expect(page.getByRole("toolbar", { name: "Calendar commands" })).toBeVisible();
  out.calendar = await chrome(page);
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.getByRole("toolbar", { name: "Contact commands" })).toBeVisible();
  out.contacts = await chrome(page);
  return out;
}

const centre = (b: Box) => b.y + b.height / 2;
const token = (page: Page, name: string) =>
  page.evaluate((n) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(n)), name);

async function expectSameChrome(page: Page) {
  const modules = await everyModule(page);
  const titlebarH = await token(page, "--titlebar-h");
  const barH = await token(page, "--commandbar-h");
  const mail = modules.mail;
  expect(mail.primaryLabel).toMatch(/New message/);
  expect(modules.calendar.primaryLabel).toMatch(/New event/);
  expect(modules.contacts.primaryLabel).toMatch(/New contact/);
  // The title bar's controls are centred on the row above its bottom border,
  // where the shell centres the macOS window buttons.
  const row = (titlebarH - 1) / 2;
  for (const [name, m] of Object.entries(modules)) {
    const where = `${name} at ${page.viewportSize()?.width}px`;
    expect(m.titlebar, where).toEqual({ ...mail.titlebar });
    expect(m.titlebar.y, where).toBe(0);
    expect(m.titlebar.height, where).toBe(titlebarH);
    expect(m.search, where).toEqual(mail.search);
    expect(centre(m.search), where).toBeCloseTo(row, 1);
    expect(m.actions, where).toEqual(mail.actions);
    for (const a of m.actions) expect(centre(a), where).toBeCloseTo(row, 1);
    // The command bar starts under the title bar and keeps its height.
    expect(m.bar.y, where).toBe(titlebarH);
    expect(m.bar.height, where).toBe(barH);
    expect(m.bar.x, where).toBe(mail.bar.x);
    expect(m.bar.width, where).toBe(mail.bar.width);
    // Its controls sit at the same heights: the primary button and the first command.
    expect(m.primary.x, where).toBe(mail.primary.x);
    expect(m.primary.y, where).toBe(mail.primary.y);
    expect(m.primary.height, where).toBe(mail.primary.height);
    expect(centre(m.primary), where).toBeCloseTo(titlebarH + (barH - 1) / 2, 1);
    expect(m.firstCommand.y, where).toBe(mail.firstCommand.y);
    expect(m.firstCommand.height, where).toBe(mail.firstCommand.height);
  }
}

for (const width of [1280, 1000, 800]) {
  test(`the title bar and command bar are the same in every module at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await expectSameChrome(page);
  });
}

test("the same in every module with the simplified command bar and comfortable density", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("commandBar", "simplified");
    localStorage.setItem("density", "comfortable");
  });
  await expectSameChrome(page);
  expect(await token(page, "--commandbar-h")).toBe(44);
});

test("the title bar leaves the window buttons their room", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  const inset = await token(page, "--traffic-light-inset");
  const x = await token(page, "--traffic-light-x");
  // 14 pt buttons 23 pt apart (macOS 27), with the same space after them as before.
  expect(inset).toBe(x + 60 + x);
  const first = await page.evaluate(() => {
    const bar = document.querySelector(".titlebar");
    const kid = bar?.firstElementChild;
    return kid ? kid.getBoundingClientRect().x : -1;
  });
  expect(first).toBeGreaterThanOrEqual(inset);
});
