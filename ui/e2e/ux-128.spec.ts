/**
 * Card ux-128: a rest on the My Day button peeks My Day over the content
 * (screens mdp-hover-1280, mdp-hover-1440, mdp-hover-900, mdp-keyboard,
 * mdp-docked, mdp-rail-overlay, mdp-spec of the Design Reference). The
 * pinned clock is Wednesday 18 November 2026, 12:00. Synthetic events only.
 */
import { expect, test, type Page } from "@playwright/test";
import { setup } from "./agenda";

const button = (page: Page) => page.locator('[data-command="myDay"]');
const peek = (page: Page) => page.locator('[data-peek="button"]');
const railPeek = (page: Page) => page.locator('[data-peek="rail"]');
const pane = (page: Page) => page.locator('aside.myday:not([data-peek])');
const box = (page: Page, sel: string) => page.locator(sel).evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);

/** Rests the pointer on the My Day button long enough for the peek. */
async function rest(page: Page) {
  await button(page).hover();
  await page.clock.runFor(600);
}

test.describe("at 1280 px", () => {
  test.beforeEach(async ({ page }) => setup(page, 1280));

  test("opens after a 500 ms rest, over the reading pane, and closes 300 ms after the pointer left", async ({ page }) => {
    const reader = await box(page, "#pane-reader");
    await button(page).hover();
    await page.clock.runFor(300);
    await expect(peek(page)).toHaveCount(0);
    await page.clock.runFor(300);
    await expect(peek(page)).toBeVisible();
    await expect(peek(page)).toHaveRole("dialog");
    await expect(peek(page)).toHaveAccessibleName("My Day");
    // Not on: the button is not pressed, nothing is remembered, nothing moved.
    await expect(button(page)).not.toHaveAttribute("aria-pressed", "true");
    expect(await page.evaluate(() => localStorage.getItem("myDay"))).not.toBe("1");
    expect((await box(page, "#pane-reader")).width).toBe(reader.width);
    // The overlay's place: the right edge, under the command bar, 264 px.
    const p = await box(page, '[data-peek="button"]');
    const shell = await box(page, ".shell");
    expect(Math.round(p.width)).toBe(264);
    expect(Math.abs(p.right - shell.right)).toBeLessThan(1);
    expect(Math.abs(p.top - shell.top)).toBeLessThan(1);
    // The pin where Close is otherwise.
    await expect(peek(page).getByRole("button", { name: "Keep My Day open" })).toBeVisible();
    await expect(peek(page).getByRole("button", { name: "Close My Day" })).toHaveCount(0);
    await expect(peek(page).getByRole("button", { name: /Vendor review prep, Room 3, now/ })).toBeVisible();
    // Onto the pane: it stays; away from both: it closes after 300 ms.
    await page.mouse.move(p.left + 100, p.top + 300);
    await page.clock.runFor(600);
    await expect(peek(page)).toBeVisible();
    await page.mouse.move(300, 400);
    await page.clock.runFor(200);
    await expect(peek(page)).toBeVisible();
    await page.clock.runFor(200);
    await expect(peek(page)).toHaveCount(0);
  });

  test("passing over the button opens nothing", async ({ page }) => {
    await button(page).hover();
    await page.clock.runFor(200);
    await page.mouse.move(300, 400);
    await page.clock.runFor(1000);
    await expect(peek(page)).toHaveCount(0);
  });

  test("a click inside holds it: leaving no longer closes it, My Day stays off; Escape closes it", async ({ page }) => {
    await rest(page);
    await peek(page).getByRole("button", { name: "Next day" }).click();
    await expect(peek(page)).toContainText("Thu 19 Nov");
    await page.mouse.move(300, 400);
    await page.clock.runFor(1000);
    await expect(peek(page)).toBeVisible();
    await expect(button(page)).not.toHaveAttribute("aria-pressed", "true");
    // Coming back over the button and away again changes nothing.
    await button(page).hover();
    await page.mouse.move(300, 400);
    await page.clock.runFor(1000);
    await expect(peek(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(peek(page)).toHaveCount(0);
    await expect(pane(page)).toHaveCount(0);
  });

  test("a click on an event shows its popover and keeps the peek; clicks outside close both", async ({ page }) => {
    await rest(page);
    await peek(page).getByRole("button", { name: /Dentist/ }).click();
    const pop = page.getByRole("dialog", { name: "Dentist" });
    await expect(pop).toBeVisible();
    await page.mouse.move(300, 400);
    await page.clock.runFor(1000);
    await expect(peek(page)).toBeVisible();
    // The first press outside closes the popover (its scrim takes it), the next the peek.
    await page.mouse.click(300, 400);
    await expect(pop).toHaveCount(0);
    await expect(peek(page)).toBeVisible();
    await page.mouse.click(300, 400);
    await expect(peek(page)).toHaveCount(0);
  });

  test("a press in the message's frame closes a held peek", async ({ page }) => {
    await rest(page);
    await peek(page).getByRole("button", { name: "Next day" }).click();
    const frame = await box(page, "#pane-reader iframe");
    await page.mouse.click(frame.left + 40, frame.top + 40);
    await expect(peek(page)).toHaveCount(0);
  });

  test("the pin turns My Day on over the content, as a click on the button", async ({ page }) => {
    await rest(page);
    await peek(page).getByRole("button", { name: "Keep My Day open" }).click();
    await expect(peek(page)).toHaveCount(0);
    await expect(pane(page)).toHaveAttribute("data-myday", "overlay");
    await expect(button(page)).toHaveAttribute("aria-pressed", "true");
    await expect(button(page)).toBeFocused();
    expect(await page.evaluate(() => localStorage.getItem("myDay"))).toBe("1");
  });

  test("a click on the button while the peek shows turns My Day on", async ({ page }) => {
    await rest(page);
    await button(page).click();
    await expect(peek(page)).toHaveCount(0);
    await expect(pane(page)).toHaveAttribute("data-myday", "overlay");
    await expect(button(page)).toHaveAttribute("aria-pressed", "true");
  });

  test("Shift+F10 opens it at once on the event in progress; Enter opens the event in Calendar", async ({ page }) => {
    await button(page).focus();
    await page.keyboard.press("Shift+F10");
    await expect(peek(page)).toBeVisible();
    await expect(page.locator(":focus")).toHaveAccessibleName(/Vendor review prep/);
    await page.keyboard.press("ArrowDown");
    await expect(page.locator(":focus")).toHaveAccessibleName(/Dentist/);
    await page.keyboard.press("Escape");
    await expect(peek(page)).toHaveCount(0);
    await expect(button(page)).toBeFocused();
    await button(page).click({ button: "right" });
    await expect(peek(page)).toBeVisible();
    await expect(page.locator(":focus")).toHaveAccessibleName(/Vendor review prep/);
    await page.keyboard.press("Enter");
    await expect(peek(page)).toHaveCount(0);
    await expect(page.locator("#pane-list")).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "Vendor review prep" })).toBeVisible();
  });

  test("while the overlay is open by a click, a rest on the button opens no peek", async ({ page }) => {
    await button(page).click();
    await expect(pane(page)).toHaveAttribute("data-myday", "overlay");
    await page.clock.runFor(800);
    await expect(peek(page)).toHaveCount(0);
  });
});

test.describe("at 1440 px", () => {
  test.beforeEach(async ({ page }) => setup(page, 1440));

  test("the peek is an overlay even where My Day docks: no column moves", async ({ page }) => {
    const list = await box(page, "#pane-list");
    const reader = await box(page, "#pane-reader");
    await rest(page);
    await expect(peek(page)).toBeVisible();
    await expect(pane(page)).toHaveCount(0);
    expect((await box(page, "#pane-list")).width).toBe(list.width);
    expect((await box(page, "#pane-reader")).width).toBe(reader.width);
    // The pin docks it.
    await peek(page).getByRole("button", { name: "Keep My Day open" }).click();
    await expect(pane(page)).toHaveAttribute("data-myday", "dock");
    await expect(peek(page)).toHaveCount(0);
  });

  test("docked, a rest on the button shows its tooltip only", async ({ page }) => {
    await button(page).click();
    await expect(pane(page)).toHaveAttribute("data-myday", "dock");
    await button(page).hover();
    await page.clock.runFor(800);
    await expect(peek(page)).toHaveCount(0);
    await button(page).click({ button: "right" });
    await expect(peek(page)).toHaveCount(0);
  });

  test("the rail's peek opens on the left, without a pin, also while My Day is docked", async ({ page }) => {
    await button(page).click();
    await page.locator('.rail [data-rail="calendar"]').hover();
    await page.clock.runFor(600);
    await expect(railPeek(page)).toBeVisible();
    await expect(railPeek(page).getByRole("button", { name: "Keep My Day open" })).toHaveCount(0);
    await expect(railPeek(page).getByRole("button", { name: "Close My Day" })).toHaveCount(0);
    const p = await box(page, '[data-peek="rail"]');
    const folders = await box(page, "#pane-folders");
    expect(Math.abs(p.left - folders.left)).toBeLessThan(1);
    // Its event popover opens to its right, away from the rail.
    await railPeek(page).getByRole("button", { name: /Dentist/ }).click();
    const pop = await page.getByRole("dialog", { name: "Dentist" }).evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);
    expect(pop.left).toBeGreaterThanOrEqual(p.right);
  });
});

test.describe("at 900 px", () => {
  test.beforeEach(async ({ page }) => setup(page, 900));

  test("no peek while the folder flyout is open; with it closed, the peek opens where the overlay does", async ({ page }) => {
    await page.getByRole("button", { name: "Show folders" }).click();
    await expect(page.locator("#pane-folders")).toBeVisible();
    await rest(page);
    await expect(peek(page)).toHaveCount(0);
    await button(page).click({ button: "right" });
    await expect(peek(page)).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Close the folder list" }).click({ force: true });
    await expect(page.locator("#pane-folders")).toBeHidden();
    await page.mouse.move(400, 400);
    await rest(page);
    await expect(peek(page)).toBeVisible();
    const p = await box(page, '[data-peek="button"]');
    const shell = await box(page, ".shell");
    expect(Math.abs(p.right - shell.right)).toBeLessThan(1);
  });
});
