/**
 * Card ux-19 (D69): the conversation view is sorted from the list header
 * like the message list. The sort button shows with conversations on, a
 * choice goes to the store's conversation query (and All Inboxes'), day
 * groups give way in other orders, and the order is kept when the view is
 * switched. The stub orders conversation rows by their own message, as the
 * stores do ("Sorting conversations" in docs/02-architecture.md).
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function start(page: Page) {
  // Only on the first load, so a test can switch the view and reload.
  await page.addInitScript(() => {
    if (localStorage.getItem("groupByConversation") === null) localStorage.setItem("groupByConversation", "true");
  });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** The senders of the listed rows, top to bottom. */
const senders = (page: Page) => page.locator("button.row .from").allInnerTexts();

test("day groups show in date order", async ({ page }) => {
  await start(page);
  await expect(page.locator("li.group").first()).toBeVisible();
});

test("conversations are sorted from the header and asked of the store in that order", async ({ page }) => {
  await start(page);
  const button = page.getByRole("button", { name: /^By Date/ });
  await expect(button).toBeVisible();
  await button.click();
  await page.getByRole("menu", { name: "Sort by" }).getByRole("menuitem", { name: "From" }).click();
  await expect
    .poll(async () => (await argsOf(page, "listConversations")).at(-1))
    .toEqual([1, 0, 200, "all", { key: "from", descending: false }]);
  await expect(page.getByRole("button", { name: /^By From/ })).toBeVisible();
  const ascending = await senders(page);
  expect(ascending.length).toBeGreaterThan(1);
  // The stub compares lower-cased text by code point, as the stores do.
  const key = (s: string) => s.toLowerCase();
  expect([...ascending].sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0))).toEqual(ascending);
  // No day groups outside date order.
  await expect(page.locator("li.group")).toHaveCount(0);

  // Choosing From again turns the order round.
  await page.getByRole("button", { name: /^By From/ }).click();
  await page.getByRole("menu", { name: "Sort by" }).getByRole("menuitem", { name: /From/ }).click();
  await expect
    .poll(async () => (await argsOf(page, "listConversations")).at(-1)?.[4])
    .toEqual({ key: "from", descending: true });
  await expect.poll(() => senders(page)).toEqual([...ascending].reverse());
});

test("the order is kept when the view switches between conversations and messages", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: /^By Date/ }).click();
  await page.getByRole("menu", { name: "Sort by" }).getByRole("menuitem", { name: "Subject" }).click();
  await expect.poll(async () => (await argsOf(page, "listConversations")).at(-1)?.[4]).toEqual({ key: "subject", descending: false });
  expect(await page.evaluate(() => localStorage.getItem("listSort"))).toBe('{"key":"subject","descending":false}');
  // Message mode reads the same preference.
  await page.evaluate(() => localStorage.setItem("groupByConversation", "false"));
  await page.reload();
  await expect(page.getByRole("button", { name: /^By Subject/ })).toBeVisible();
  await expect
    .poll(async () => (await argsOf(page, "listEmails")).at(-1)?.[3])
    .toEqual({ key: "subject", descending: false, read: "all" });
});
