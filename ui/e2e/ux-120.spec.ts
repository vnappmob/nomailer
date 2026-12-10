/**
 * Card ux-120: the split arrow on the primary command-bar button and its menu
 * (New message, New event, New meeting, New contact, New contact group,
 * Message from template…), in Mail, Calendar and Contacts, with the mouse
 * and the keyboard, in the Simplified bar and a 900 px window, and ⌘N
 * (Ctrl+N) per module. Screens #mail-newmenu … #mail-newmenu-spec.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, noAutoOpen, pinClock } from "./helpers";

interface Recorded {
  method: string;
  args: unknown[];
}
const argsOf = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args), method);

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
  await pinClock(page);
});

const MOD = process.platform === "darwin" ? "Meta" : "Control";
const arrow = (page: Page) => page.getByRole("button", { name: "More new items" });
const menu = (page: Page) => page.getByRole("menu", { name: "New items" });
const items = (page: Page) => menu(page).getByRole("menuitem");

async function open(page: Page, module: "Mail" | "Calendar" | "Contacts" = "Mail") {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  if (module !== "Mail") {
    await page.getByRole("button", { name: module }).first().click();
    await expect(page.getByRole("toolbar", { name: module === "Calendar" ? "Calendar commands" : "Contact commands" })).toBeVisible();
  }
}

/** The menu's rows: label, and the short reason of a dimmed row. */
async function rows(page: Page) {
  return menu(page).evaluate((m) =>
    [...m.querySelectorAll<HTMLButtonElement>("button[role=menuitem]")].map((b) => {
      const note = b.querySelector(".note")?.textContent?.trim();
      const text = b.querySelector(".text")?.textContent?.trim() ?? "";
      return note ? `${text} [${note}]` : text;
    }),
  );
}

test("Mail: the arrow opens the menu under the button, 292 px wide, in the designed order", async ({ page }) => {
  await open(page);
  await expect(arrow(page)).toHaveAttribute("aria-expanded", "false");
  await expect(arrow(page)).toHaveAttribute("aria-haspopup", "menu");
  await arrow(page).click();
  await expect(menu(page)).toBeVisible();
  await expect(arrow(page)).toHaveAttribute("aria-expanded", "true");
  expect(await rows(page)).toEqual(["New message", "New event", "New meeting", "New contact", "Message from template…"]);
  await expect(items(page).first()).toContainText(process.platform === "darwin" ? "⌘N" : "Ctrl+N");
  // Separators after the module's own item and before the template.
  await expect(menu(page).getByRole("separator")).toHaveCount(2);
  const split = await page.locator('[data-command="new"]').boundingBox();
  const box = await menu(page).boundingBox();
  expect(box!.width).toBe(292);
  expect(Math.abs(box!.x - split!.x)).toBeLessThan(1);
  expect(Math.abs(box!.y - (split!.y + split!.height + 4))).toBeLessThan(1);
  // Rows are 28 px high.
  expect((await items(page).first().boundingBox())!.height).toBe(28);
  // A second click on the arrow closes the menu.
  await arrow(page).click();
  await expect(menu(page)).toHaveCount(0);
  await expect(arrow(page)).toHaveAttribute("aria-expanded", "false");
});

test("Mail: the main part still writes a new message; the arrow is 30 px beside it", async ({ page }) => {
  await open(page);
  const main = page.locator('[data-command="new"] button.main');
  await expect(main).toHaveText("New message");
  const m = (await main.boundingBox())!;
  const a = (await arrow(page).boundingBox())!;
  expect(a.width).toBe(30);
  expect(Math.abs(a.x - (m.x + m.width))).toBeLessThan(1);
  expect(a.height).toBe(m.height);
  await main.click();
  await expect.poll(() => calls(page)).toContain("createDraft");
  await expect(menu(page)).toHaveCount(0);
});

test("Mail: New event and New meeting switch to Calendar and open the editor", async ({ page }) => {
  await open(page);
  await arrow(page).click();
  await items(page).filter({ hasText: "New event" }).click();
  await expect(page.getByRole("toolbar", { name: "Calendar commands" })).toBeVisible();
  await expect(page.getByRole("dialog", { name: "New event" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "New event" })).toHaveCount(0);
  // Back in Mail, and the request is not taken again when Calendar opens next.
  await page.getByRole("button", { name: "Mail" }).first().click();
  await arrow(page).click();
  await items(page).filter({ hasText: "New meeting" }).click();
  await expect(page.locator("#event-attendees")).toBeFocused();
  expect(await calls(page)).not.toContain("calendar.createEvent");
});

test("Mail: New contact opens an empty contact form in Contacts", async ({ page }) => {
  await open(page);
  await arrow(page).click();
  await items(page).filter({ hasText: "New contact" }).click();
  await expect(page.getByRole("toolbar", { name: "Contact commands" })).toBeVisible();
  await expect(page.getByRole("region", { name: "New contact" })).toBeVisible();
});

test("Message from template… opens the composer window with the Insert template picker", async ({ page }) => {
  await open(page);
  await arrow(page).click();
  await items(page).filter({ hasText: "Message from template…" }).click();
  await expect.poll(() => argsOf(page, "openComposer")).toHaveLength(1);
  expect((await argsOf(page, "openComposer"))[0]![1]).toBe("template");
  // The window it opens.
  await page.goto("/?window=composer&draft=100&open=template");
  await expect(page.getByTestId("template-menu")).toBeVisible();
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator(".ProseMirror")).toBeVisible();
  await expect(page.getByTestId("template-menu")).toHaveCount(0);
});

test("Keyboard: → reaches the arrow; Enter, Space and ↓ open the menu on its first item; ↓ does not open the next message", async ({ page }) => {
  await open(page);
  await page.locator("button.row").first().click();
  const selected = () => page.locator("button.row.active").first().getAttribute("id");
  const before = await selected();
  await page.locator('[data-command="new"] button.main').focus();
  await page.keyboard.press("ArrowRight");
  await expect(arrow(page)).toBeFocused();
  for (const key of ["Enter", " ", "ArrowDown"]) {
    await page.keyboard.press(key);
    await expect(menu(page)).toBeVisible();
    await expect(items(page).first()).toBeFocused();
    // ↓ moves inside the menu, a letter jumps to the next item starting with it.
    await page.keyboard.press("ArrowDown");
    await expect(items(page).nth(1)).toBeFocused();
    await page.keyboard.press("m");
    await expect(items(page).filter({ hasText: "Message from template…" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(menu(page)).toHaveCount(0);
    await expect(arrow(page)).toBeFocused();
  }
  expect(await selected()).toBe(before);
  // Tab closes it too, focus back on the arrow.
  await page.keyboard.press("Enter");
  await expect(menu(page)).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(menu(page)).toHaveCount(0);
  await expect(arrow(page)).toBeFocused();
  // ← goes back to the main part; both stay one Tab stop of the bar.
  await page.keyboard.press("ArrowLeft");
  await expect(page.locator('[data-command="new"] button.main')).toBeFocused();
});

test("Keyboard: Enter on an item runs it after the menu closed", async ({ page }) => {
  await open(page);
  await arrow(page).focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(items(page).filter({ hasText: "New event" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu(page)).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "New event" })).toBeVisible();
});

test("Calendar: New event and New meeting first; New message and New contact from there", async ({ page }) => {
  await open(page, "Calendar");
  await arrow(page).click();
  expect(await rows(page)).toEqual(["New event", "New meeting", "New message", "New contact", "Message from template…"]);
  await items(page).filter({ hasText: "New meeting" }).click();
  await expect(page.locator("#event-attendees")).toBeFocused();
  await page.keyboard.press("Escape");
  await arrow(page).click();
  await items(page).filter({ hasText: "New message" }).click();
  await expect.poll(() => argsOf(page, "openComposer")).toHaveLength(1);
  // The Calendar stays.
  await expect(page.getByRole("toolbar", { name: "Calendar commands" })).toBeVisible();
});

test("Calendar: ⌘N (Ctrl+N) opens a new event", async ({ page }) => {
  await open(page, "Calendar");
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
  await page.locator("body").press(`${MOD}+n`);
  await expect(page.getByRole("dialog", { name: "New event" })).toBeVisible();
  expect(await calls(page)).not.toContain("createDraft");
});

test("Contacts: New contact and New contact group first; ⌘N opens a new contact", async ({ page }) => {
  await open(page, "Contacts");
  await arrow(page).click();
  expect(await rows(page)).toEqual(["New contact", "New contact group", "New message", "New event", "New meeting", "Message from template…"]);
  await items(page).filter({ hasText: "New contact group" }).click();
  await expect(page.getByRole("textbox", { name: "Group name" })).toBeFocused();
  await page.keyboard.press("Escape");
  await page.locator("body").press(`${MOD}+n`);
  await expect(page.getByRole("region", { name: "New contact" })).toBeVisible();
  expect(await calls(page)).not.toContain("createDraft");
});

test("Mail: ⌘N still writes a new message", async ({ page }) => {
  await open(page);
  await page.locator("body").press(`${MOD}+n`);
  await expect.poll(() => calls(page)).toContain("createDraft");
});

test("Items without a fitting account are dimmed with a short reason and a tooltip; the arrow stays usable", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { "calendar.listCalendars": [] };
  });
  await open(page);
  await arrow(page).click();
  expect(await rows(page)).toEqual(["New message", "New event [No calendar]", "New meeting [No calendar]", "New contact", "Message from template…"]);
  const ev = items(page).filter({ hasText: "New event" });
  await expect(ev).toBeDisabled();
  await expect(ev.locator("xpath=..")).toHaveAttribute("title", "No calendar can be changed. Add an account with calendars in Settings › Accounts.");
  // Dimmed items are skipped by the keys.
  await page.keyboard.press("ArrowDown");
  await expect(items(page).filter({ hasText: "New contact" })).toBeFocused();
});

test("Simplified: the button keeps the control height, the arrow is 24 px, the menu is the same", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("commandBar", "simplified"));
  await open(page);
  const main = (await page.locator('[data-command="new"] button.main').boundingBox())!;
  const a = (await arrow(page).boundingBox())!;
  expect(a.width).toBe(24);
  expect(a.height).toBe(main.height);
  await arrow(page).click();
  expect(await rows(page)).toEqual(["New message", "New event", "New meeting", "New contact", "Message from template…"]);
  const box = (await menu(page).boundingBox())!;
  expect(Math.abs(box.y - (a.y + a.height + 4))).toBeLessThan(1);
});

test("900 px: other commands go into More, the button and its arrow never do, and More lists no New item", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 760 });
  await open(page);
  await expect(page.locator(".work [role=toolbar] button.more .count")).toBeVisible();
  await expect(arrow(page)).toBeVisible();
  await expect(page.locator('[data-command="new"] button.main')).toBeVisible();
  await page.locator(".work [role=toolbar] button.more").click();
  const more = page.getByRole("menu").first();
  await expect(more).toBeVisible();
  await expect(more.getByRole("menuitem", { name: /^New / })).toHaveCount(0);
  await expect(more.getByRole("menuitem", { name: /from template/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await arrow(page).click();
  const box = (await menu(page).boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(900);
});
