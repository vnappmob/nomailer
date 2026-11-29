/**
 * Card ux-47 (D53): the rail's account icons filter Mail, sit right under
 * Mail, and Calendar, Contacts and Settings stay pinned at the bottom of the
 * rail while the icons scroll ("Rail account filter" in
 * docs/02-architecture.md). The stub has Work (with a linked Team Mailbox),
 * Personal and Harbor Shop, or twelve synthetic accounts.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { dragWithMouse } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** `count` own accounts (3 by default: Work with a linked Team Mailbox, Personal, Harbor Shop). */
async function accounts(page: Page, count = 3) {
  await page.addInitScript((count) => {
    const folder = (id: number, name: string, role: string | null, unread = 0) => ({
      id,
      name,
      role,
      parentId: null,
      total: unread,
      unread,
      listComplete: true,
    });
    const list =
      count === 3
        ? [
            { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: true },
            { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
            { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test" },
            { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: true, contacts: false },
          ]
        : Array.from({ length: count }, (_, i) => ({
            id: i + 1,
            name: `Account ${i + 1}`,
            username: `user${i + 1}@example.test`,
            isDefault: i === 0,
            calendar: false,
            contacts: false,
          }));
    const boxes: Record<number, unknown[]> =
      count === 3
        ? {
            1: [folder(1, "Inbox", "inbox", 5), folder(6, "Projects", null)],
            2: [folder(21, "Inbox", "inbox", 4), folder(22, "Sent", "sent")],
            3: [folder(31, "Inbox", "inbox", 7)],
            4: [folder(41, "Inbox", "inbox", 3)],
          }
        : Object.fromEntries(list.map((a) => [a.id, [folder(a.id * 100, "Inbox", "inbox", a.id)]]));
    window.__nomailerStubOverrides = {
      listAccounts: list,
      listMailboxes: (accountId: unknown) => boxes[accountId as number] ?? [],
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  }, count);
}

const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });
const mail = (page: Page) => rail(page).getByRole("button", { name: /Mail$/ });
const icons = (page: Page) => rail(page).getByRole("group", { name: "Accounts" }).getByRole("button");
const pane = (page: Page) => page.locator("#pane-folders");
const headers = (page: Page) =>
  pane(page)
    .locator("[data-account]")
    .evaluateAll((els) => els.map((e) => Number(e.getAttribute("data-account"))));
const folderButton = (page: Page, id: number) => pane(page).locator(`[data-folder="${id}"]`);
const listed = async (page: Page) =>
  [...(await argsOf(page, "listEmails")), ...(await argsOf(page, "listConversations"))].map((a) => a[0]);
const box = async (page: Page, name: string | RegExp) => {
  const b = await rail(page).getByRole("button", { name }).boundingBox();
  if (!b) throw new Error(`no ${String(name)}`);
  return b;
};

test("the rail is Mail, the account icons, then Calendar, Contacts and Settings at the bottom", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await expect(icons(page)).toHaveCount(3);
  const names = await rail(page)
    .locator(":scope > button, :scope > div > div > button, :scope > div > button")
    .evaluateAll((els) => els.map((e) => (e.textContent ?? "").replace(/\d+|unread/g, "").trim()));
  expect(names).toEqual(["Mail", "W", "P", "HS", "Calendar", "Contacts", "Settings"]);
  const nav = await rail(page).boundingBox();
  const settings = await box(page, "Settings");
  // Settings at the bottom, Contacts and Calendar right above it.
  expect(Math.abs(nav!.y + nav!.height - (settings.y + settings.height))).toBeLessThan(24);
  const contacts = await box(page, "Contacts");
  const calendar = await box(page, "Calendar");
  expect(contacts.y + contacts.height).toBeLessThanOrEqual(settings.y + 1);
  expect(calendar.y + calendar.height).toBeLessThanOrEqual(contacts.y + 1);
  expect(settings.y - (calendar.y + calendar.height)).toBeLessThan(120);
});

test("Mail is selected at start and every account is in the folder pane", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await expect(mail(page)).toHaveAttribute("aria-current", "page");
  for (const i of [0, 1, 2]) await expect(icons(page).nth(i)).not.toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([1, 3, 2, 4]);
  await expect(pane(page).getByRole("list", { name: "All accounts" })).toBeVisible();
});

test("an account icon shows only that account's mailbox; Mail shows every account again", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await expect.poll(() => headers(page)).toEqual([1, 3, 2, 4]);
  await icons(page).nth(1).click();
  await expect(icons(page).nth(1)).toHaveAttribute("aria-current", "page");
  await expect(mail(page)).not.toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([2]);
  await expect(folderButton(page, 21)).toHaveClass(/active/);
  await expect.poll(() => listed(page)).toContain(21);
  // The unified views are hidden while an account is chosen.
  await expect(pane(page).getByRole("list", { name: "All accounts" })).toHaveCount(0);
  await expect(page.locator("[data-view]")).toHaveCount(0);

  // Work keeps its linked Team Mailbox under it.
  await icons(page).nth(0).click();
  await expect.poll(() => headers(page)).toEqual([1, 3]);
  await expect(folderButton(page, 1)).toHaveClass(/active/);

  // A folder of the account chosen stays selected when going back to every account.
  await folderButton(page, 6).click();
  await expect.poll(() => listed(page)).toContain(6);
  await mail(page).click();
  await expect(mail(page)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([1, 3, 2, 4]);
  await expect(folderButton(page, 6)).toHaveClass(/active/);
  await expect(pane(page).getByRole("list", { name: "All accounts" })).toBeVisible();
});

test("switching from one account icon to another never selects Mail on the way", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await icons(page).nth(1).click();
  await expect(icons(page).nth(1)).toHaveAttribute("aria-current", "page");
  // Record every change of Mail's selected state from here on.
  await mail(page).evaluate((el) => {
    const seen: (string | null)[] = [];
    (window as unknown as { __mailCurrent: (string | null)[] }).__mailCurrent = seen;
    new MutationObserver(() => seen.push(el.getAttribute("aria-current"))).observe(el, {
      attributes: true,
      attributeFilter: ["aria-current"],
    });
  });
  await icons(page).nth(2).click();
  await expect(icons(page).nth(2)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([4]);
  await icons(page).nth(0).click();
  await expect(icons(page).nth(0)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([1, 3]);
  const seen = await page.evaluate(() => (window as unknown as { __mailCurrent: (string | null)[] }).__mailCurrent);
  expect(seen).not.toContain("page");
});

test("the arrow keys of the folder pane stay inside the chosen account", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await icons(page).nth(1).click();
  await expect(folderButton(page, 21)).toHaveClass(/active/);
  await folderButton(page, 21).focus();
  await page.keyboard.press("ArrowDown");
  await expect(folderButton(page, 22)).toBeFocused();
  await page.keyboard.press("ArrowDown");
  // The last folder: nothing of another account below it.
  const focused = await page.evaluate(() => document.activeElement?.getAttribute("data-folder"));
  expect(["22"]).toContain(focused);
});

test("the filter is kept through Calendar and Contacts; an icon there opens Mail filtered", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await icons(page).nth(2).click();
  await expect.poll(() => headers(page)).toEqual([4]);
  await rail(page).getByRole("button", { name: "Calendar" }).click();
  await expect(rail(page).getByRole("button", { name: "Calendar" })).toHaveAttribute("aria-current", "page");
  await expect(icons(page).nth(2)).toHaveClass(/current/);
  await mail(page).click();
  await expect(icons(page).nth(2)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([4]);

  await rail(page).getByRole("button", { name: "Contacts" }).click();
  await icons(page).nth(1).click();
  await expect(icons(page).nth(1)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([2]);
  await expect(folderButton(page, 21)).toHaveClass(/active/);
});

test("with one account the rail has Mail, then Calendar, Contacts and Settings at the bottom", async ({ page }) => {
  await page.goto("/");
  await expect(rail(page).getByRole("group", { name: "Accounts" })).toHaveCount(0);
  await expect(mail(page)).toHaveAttribute("aria-current", "page");
  const nav = await rail(page).boundingBox();
  const settings = await box(page, "Settings");
  const calendar = await box(page, "Calendar");
  const m = await box(page, /Mail$/);
  expect(Math.abs(nav!.y + nav!.height - (settings.y + settings.height))).toBeLessThan(24);
  // Calendar sits with the bottom group, far from Mail.
  expect(calendar.y - (m.y + m.height)).toBeGreaterThan(200);
});

test("twelve accounts in a short window: the icons scroll, Calendar and Contacts stay at the bottom", async ({ page }) => {
  await accounts(page, 12);
  await page.setViewportSize({ width: 1100, height: 520 });
  await page.goto("/");
  await expect(icons(page)).toHaveCount(12);
  const nav = (await rail(page).boundingBox())!;
  for (const name of [/Mail$/, "Calendar", "Contacts", "Settings"]) {
    const b = await box(page, name);
    expect(b.y).toBeGreaterThanOrEqual(nav.y - 1);
    expect(b.y + b.height).toBeLessThanOrEqual(nav.y + nav.height + 1);
  }
  const area = rail(page).getByRole("group", { name: "Accounts" });
  const scroll = await area.evaluate((el) => ({ top: el.scrollTop, client: el.clientHeight, height: el.scrollHeight }));
  expect(scroll.height).toBeGreaterThan(scroll.client);
  // The last icon is reached by scrolling and works.
  await icons(page).nth(11).scrollIntoViewIfNeeded();
  await icons(page).nth(11).click();
  await expect(icons(page).nth(11)).toHaveAttribute("aria-current", "page");
  await expect.poll(() => headers(page)).toEqual([12]);
  const calendar = await box(page, "Calendar");
  expect(calendar.y + calendar.height).toBeLessThanOrEqual(nav.y + nav.height + 1);
  // No page-level scroll appeared.
  expect(await page.evaluate(() => document.scrollingElement!.scrollHeight <= window.innerHeight + 1)).toBe(true);
});

test("dragging an icon still reorders the accounts", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  const work = icons(page).nth(0);
  await dragWithMouse(page, icons(page).nth(2), work, 4);
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[4, 1, 2]]);
});

test("the rail keeps its keyboard: arrows between modules, Tab into the icons, Enter filters", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await mail(page).focus();
  await page.keyboard.press("ArrowDown");
  await expect(rail(page).getByRole("button", { name: "Calendar" })).toBeFocused();
  await page.keyboard.press("End");
  await expect(rail(page).getByRole("button", { name: "Settings" })).toBeFocused();
  await page.keyboard.press("Home");
  await expect(mail(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(icons(page).nth(0)).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(icons(page).nth(1)).toBeFocused();
  await expect(icons(page).nth(1)).toHaveAccessibleName("Personal · minh@home.example.test, 4 unread");
  await page.keyboard.press("Enter");
  await expect.poll(() => headers(page)).toEqual([2]);
});
