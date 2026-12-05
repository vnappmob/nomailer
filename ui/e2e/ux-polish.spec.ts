/**
 * Card ux-01: the first UX polish pass, checked in WebKit against the stub
 * bridge. Each test names the finding it covers in the card's audit.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock, noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

for (const size of [
  { width: 1280, height: 800 },
  { width: 760, height: 560 },
]) {
  test(`F1: the panes fill a ${size.width} px window without overflowing it`, async ({ page }) => {
    await page.setViewportSize(size);
    await openInbox(page);
    const work = (await page.locator(".work").boundingBox())!;
    const status = (await page.locator("footer.status").boundingBox())!;
    // The work area reaches the status bar and stops at the window's edge.
    expect(Math.round(work.y + work.height)).toBe(Math.round(status.y));
    expect(Math.round(work.x + work.width)).toBe(size.width);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(size.width);
  });
}

test("F3: message commands look disabled until a message is open", async ({ page }) => {
  await openInbox(page);
  const del = page.locator(".bar button", { hasText: "Delete" });
  await expect(del).toBeDisabled();
  const colour = (sel: string) => page.locator(sel).first().evaluate((el) => getComputedStyle(el).color);
  const disabled = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--text-disabled)";
    document.body.append(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  expect(await colour(".bar button:has-text('Delete')")).toBe(disabled);
  await page.locator("button.row").first().click();
  await expect(del).toBeEnabled();
  expect(await colour(".bar button:has-text('Delete')")).not.toBe(disabled);
});

test("F5: Tab reaches the folders and the message list; arrows move between folders", async ({ page }) => {
  await openInbox(page);
  await page.getByLabel("Search mail, calendar and contacts").focus();
  const seen: string[] = [];
  // The title bar, the rail and the command bar come first since ux-03 (K1).
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Tab");
    seen.push(await page.evaluate(() => (document.activeElement?.matches("[data-folder]") ? "folder" : document.activeElement?.matches("button.row") ? "row" : "other")));
  }
  expect(seen).toContain("folder");
  expect(seen).toContain("row");
  // The open folder is the tab stop; Down moves to the next folder.
  await page.locator("[data-folder].active").last().focus();
  await page.keyboard.press("ArrowDown");
  await expect(page.locator("[data-folder]:focus")).toHaveText(/Drafts/);
});

test("F6: the reading pane shows a friendly date without seconds", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  const date = page.locator(".when .date");
  await expect(date).toHaveText(/^Today \d{1,2}[:.]\d{2}( ?[AP]M)?$/);
  await expect(date).toHaveAttribute("title", /\d/);
});

test("F8: an empty folder says which folder is empty", async ({ page }) => {
  await openInbox(page);
  const folder = page.locator(".tree").getByText("Projects", { exact: true });
  await folder.click();
  await expect(page.getByRole("heading", { name: "Nothing in Projects" })).toBeVisible();
  await expect(page.getByText("Drag messages here, or use Move to.")).toBeVisible();
});

test("F9: the reading pane explains that nothing is selected", async ({ page }) => {
  await openInbox(page);
  await expect(page.getByText("Select a message to read it", { exact: true })).toBeVisible();
});

test("F10: a search with no results says so and suggests what to change", async ({ page }) => {
  await openInbox(page);
  const box = page.getByLabel("Search mail, calendar and contacts");
  await box.fill("zzzz");
  await box.press("Enter");
  await expect(page.getByRole("heading", { name: "No results" })).toBeVisible();
  await expect(page.getByText(/Nothing matches “zzzz”/)).toBeVisible();
});

test("F12: rows in a multiple selection show no quick-action bar", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.locator("button.row").nth(2).click({ modifiers: ["Shift"] });
  await expect(page.getByText("3 selected")).toBeVisible();
  await expect(page.getByRole("toolbar", { name: "Quick actions" })).toHaveCount(0);
});

test("F2: the month view fills the pane and shows today's event", async ({ page }) => {
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /^Month/ }).first().click();
  const month = (await page.locator(".month").boundingBox())!;
  const view = (await page.locator(".view").boundingBox())!;
  expect(Math.round(month.height)).toBe(Math.round(view.height));
  await expect(page.locator(".month .event", { hasText: "Team meeting" })).toBeVisible();
});

test("F13: the attendees of a new event are a visible field", async ({ page }) => {
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /New event/ }).first().click();
  const field = page.getByPlaceholder("Add people");
  await expect(field).toBeVisible();
  const border = await page.locator(".attendees").evaluate((el) => getComputedStyle(el).borderTopStyle);
  expect(border).toBe("solid");
});

test("F14: adding an account in Settings has Cancel beside Continue", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).click();
  const cancel = page.getByRole("button", { name: "Cancel" });
  const go = page.getByRole("button", { name: "Continue" });
  const a = (await cancel.boundingBox())!;
  const b = (await go.boundingBox())!;
  // One row, the primary last.
  expect(Math.abs(a.y - b.y)).toBeLessThan(2);
  expect(a.x).toBeLessThan(b.x);
  expect(await go.evaluate((el) => Number(getComputedStyle(el).fontWeight))).toBeGreaterThanOrEqual(600);
  await cancel.click();
  await expect(go).toHaveCount(0);
});

test("F16: the composer's formatting buttons are icons with names", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  for (const name of ["Bold", "Italic", "Underline", "Bulleted list", "Numbered list", "Link", "Insert a picture"]) {
    await expect(page.getByRole("toolbar", { name: "Formatting" }).getByRole("button", { name })).toBeVisible();
  }
  await expect(page.getByRole("button", { name: "Bold" })).toHaveAttribute("aria-pressed", "false");
});
