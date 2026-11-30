/**
 * Card ux-64: Settings > Accounts is a compact list (design reference
 * "settings-accounts", "settings-accounts-drag", "settings-account-details",
 * "settings-accounts-menu-review"): one row of fixed height per account, and
 * everything else about an account (name and colour, quota, server settings,
 * offline mail, what others share) in an "Account details" sheet. Layout
 * only: the behaviour behind each control is the one it had under the row.
 */
import { expect, test, type Page } from "@playwright/test";
import { dragWithMouse, openDetails } from "./helpers";

const MB = 1024 * 1024;
type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function withAccounts(page: Page) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript((offline) => {
    type A = { id: number; name: string; username: string; isDefault: boolean; colour: number };
    const list: A[] = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1 },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
      { id: 4, name: "Shop", username: "orders@harbor-shop.example.test", isDefault: false, colour: 4 },
    ];
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      renameAccount: (id: unknown, name: unknown) => {
        const a = list.find((x) => x.id === id);
        if (a) a.name = name as string;
      },
      setAccountOrder: (ids: unknown) => {
        const order = ids as number[];
        const next = order.map((id) => list.find((x) => x.id === id)).filter((x): x is A => !!x);
        list.splice(0, list.length, ...next);
      },
      offlineMail: () => offline,
      accountQuota: { used: 6_900_000_000, limit: 9_300_000_000, percent: 74, level: "ok" },
    };
  }, {
    kind: "offline",
    windowMonths: 3,
    cacheMb: 2048,
    bodyBytes: 640 * MB,
    searchBytes: 85 * MB,
    stored: 12340,
    total: 48200,
    complete: false,
    state: "downloading",
    slow: false,
    cutAt: null,
    serverSearch: true,
  });
}

const rows = (page: Page) => page.locator("[data-account-row]");

test("ux-64: every account is one compact row of the same height; nothing else sits under it", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  await expect(rows(page)).toHaveCount(3);
  const heights = await rows(page).evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height));
  expect(heights).toEqual([56, 56, 56]);
  const first = rows(page).first();
  await expect(first.getByRole("button", { name: "Reorder Work" })).toBeVisible();
  await expect(first).toContainText("Work");
  await expect(first).toContainText("Default");
  await expect(first).toContainText("minh.tran@example.test");
  await expect(first.locator("[data-sync-dot]")).toHaveAttribute("title", /No problems reported/);
  await expect(first.getByRole("button", { name: "More actions for Work" })).toBeVisible();
  // What used to sit under each row is not in the list.
  await expect(page.locator(".accounts [data-offline-mail]")).toHaveCount(0);
  await expect(page.locator(".accounts [data-quota-account]")).toHaveCount(0);
  await expect(page.locator(".accounts [data-offline-window]")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Change settings…" })).toHaveCount(0);
  await page.screenshot({ path: "test-results/ux-64-list.png" });
});

test("ux-64: a click on a row opens the details sheet; Done and Escape close it", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Personal");
  await expect(sheet.getByText("Account details", { exact: true })).toBeVisible();
  await expect(sheet.getByRole("heading", { name: "Personal" })).toBeVisible();
  await expect(sheet).toContainText("minh@home.example.test");
  await expect(sheet.getByLabel("Account name")).toHaveValue("Personal");
  await expect(sheet.getByRole("group", { name: "Colour of Personal" }).getByRole("button")).toHaveCount(8);
  await expect(sheet.locator("[data-quota-account]")).toContainText("of 8.7 GB used (74%)");
  await expect(sheet.getByRole("button", { name: "Set as default" })).toBeEnabled();
  // Remove is a danger zone at the foot of General; the footer holds Done only.
  await expect(sheet.getByRole("button", { name: "Remove…", exact: true })).toBeVisible();
  await expect(sheet.locator(".sft").getByRole("button")).toHaveText(["Done"]);
  await page.screenshot({ path: "test-results/ux-64-details.png" });
  await sheet.getByRole("tab", { name: "Server" }).click();
  for (const name of ["Change settings…", "Update password…", "Repair…"]) await expect(sheet.getByRole("button", { name })).toBeVisible();
  await page.screenshot({ path: "test-results/ux-64-details-server.png" });
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toHaveCount(0);
  await expect(page.locator("[data-account-row='2'] [data-open-details]")).toBeFocused();
  // The same row from the keyboard, and Escape.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "Account details" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);
  // Done and Escape change nothing by themselves.
  expect(await argsOf(page, "renameAccount")).toEqual([]);
  expect(await argsOf(page, "setDefaultAccount")).toEqual([]);
});

test("ux-64: More actions starts with Account details… and opens the sheet", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  await page.getByRole("button", { name: "More actions for Shop" }).click();
  const menu = page.getByRole("menu", { name: "Actions for Shop" });
  await expect(menu.getByRole("menuitem").first()).toHaveText("Account details…");
  await menu.getByRole("menuitem", { name: "Account details…" }).click();
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet.getByLabel("Account name")).toHaveValue("Shop");
});

test("ux-64: the name saves from the sheet; Set as default and Remove… work there", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Shop");
  await sheet.getByLabel("Account name").fill("Harbor Shop");
  await sheet.getByLabel("Account name").press("Enter");
  await expect.poll(() => argsOf(page, "renameAccount")).toEqual([[4, "Harbor Shop"]]);
  await expect(page.locator("[data-account-row='4']")).toContainText("Harbor Shop");
  await sheet.getByRole("button", { name: "Set as default" }).click();
  await expect.poll(() => argsOf(page, "setDefaultAccount")).toEqual([[4]]);
  await sheet.getByRole("button", { name: "Remove…", exact: true }).click();
  const confirm = page.getByRole("alertdialog", { name: "Remove account" });
  await expect(confirm).toContainText("Remove Harbor Shop?");
  await confirm.getByRole("button", { name: "Remove", exact: true }).click();
  await expect.poll(() => argsOf(page, "removeAccount")).toEqual([[4]]);
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);
});

test("ux-64: Offline mail is edited in the sheet", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work", "Offline mail");
  const group = sheet.getByRole("group", { name: /^Offline mail/ });
  await expect(group.getByLabel("Download message contents")).toHaveValue("3");
  await expect(group.getByLabel("Storage limit")).toHaveValue("2048");
  await expect(group.getByRole("progressbar", { name: "Storage used" })).toHaveAttribute("aria-valuenow", "31");
  await expect(group.locator("[data-offline-status]")).toContainText("Message list: 12,340 of 48,200 messages.");
  await group.getByLabel("Download message contents").selectOption("6");
  await group.getByLabel("Storage limit").selectOption("none");
  expect(await argsOf(page, "setBodyPolicy")).toEqual([
    [1, 6, 2048],
    [1, 3, null],
  ]);
});

test("ux-64: dragging a row keeps the list's height: the row floats and a gap of its size takes its place", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const list = page.locator(".accounts");
  const before = (await list.boundingBox())!.height;
  const from = rows(page).nth(2);
  const box = (await from.boundingBox())!;
  const first = (await rows(page).first().boundingBox())!;
  await page.mouse.move(box.x + 120, box.y + 28);
  await page.mouse.down();
  await page.mouse.move(box.x + 124, box.y + 20, { steps: 3 });
  await page.mouse.move(first.x + 120, first.y + 8, { steps: 10 });
  await expect(page.locator(".drag-ghost")).toHaveCount(1);
  const ghost = (await page.locator(".drag-ghost").boundingBox())!;
  expect(Math.round(ghost.height)).toBe(56);
  await expect(page.locator("[data-drop-gap]")).toHaveCount(1);
  expect(Math.abs((await list.boundingBox())!.height - before)).toBeLessThan(1);
  // The gap is above the first row's place now; the other rows are whole rows.
  const order = await page.locator("[data-account-row], [data-drop-gap]").evaluateAll((els) =>
    els.map((e) => (e.hasAttribute("data-drop-gap") ? "gap" : e.getAttribute("data-account-row"))),
  );
  expect(order).toEqual(["gap", "1", "2"]);
  await page.screenshot({ path: "test-results/ux-64-drag.png" });
  await page.mouse.up();
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[4, 1, 2]]);
  await expect(page.locator("[data-drop-gap]")).toHaveCount(0);
  await expect(rows(page).first()).toHaveAttribute("data-account-row", "4");
});

test("ux-64: a drag by the handle still reorders, and Escape cancels it", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  await dragWithMouse(page, rows(page).nth(2).locator(".grip"), rows(page).first(), 3);
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[4, 1, 2]]);
  // A press on the row's name that moves less than the threshold is a click: it opens the details.
  await rows(page).nth(1).locator("[data-open-details]").click();
  await expect(page.getByRole("dialog", { name: "Account details" })).toBeVisible();
  await page.keyboard.press("Escape");
  const box = (await rows(page).nth(2).boundingBox())!;
  await page.mouse.move(box.x + 120, box.y + 28);
  await page.mouse.down();
  await page.mouse.move(box.x + 124, box.y - 40, { steps: 6 });
  await expect(page.locator("[data-drop-gap]")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator("[data-drop-gap]")).toHaveCount(0);
  expect((await argsOf(page, "setAccountOrder")).length).toBe(1);
  await expect(page.getByRole("dialog", { name: "Account details" })).toHaveCount(0);
});

test("ux-64: the sheet has tabs with arrow-key navigation; only the tabs that apply", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await openDetails(page, "Work");
  const tabs = sheet.getByRole("tablist", { name: "Account details" });
  // A mail account that offers Offline mail and has nothing shared: no Sharing tab.
  await expect(tabs.getByRole("tab")).toHaveText(["General", "Server", "Offline mail"]);
  const general = tabs.getByRole("tab", { name: "General" });
  await expect(general).toHaveAttribute("aria-selected", "true");
  const panel = sheet.getByRole("tabpanel");
  await expect(panel).toHaveAttribute("aria-labelledby", "ad-tab-general");
  await expect(panel.getByLabel("Account name")).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Change settings…" })).toHaveCount(0);
  // Right selects and focuses the next tab, wrapping at the end; the others are out of the Tab order.
  await general.focus();
  await page.keyboard.press("ArrowRight");
  const server = tabs.getByRole("tab", { name: "Server" });
  await expect(server).toBeFocused();
  await expect(server).toHaveAttribute("aria-selected", "true");
  await expect(general).toHaveAttribute("tabindex", "-1");
  await expect(panel.getByRole("button", { name: "Change settings…" })).toBeVisible();
  await expect(panel.getByLabel("Account name")).toHaveCount(0);
  await page.keyboard.press("ArrowRight");
  await expect(tabs.getByRole("tab", { name: "Offline mail" })).toBeFocused();
  await expect(panel.getByLabel("Storage limit")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(general).toBeFocused();
  await page.keyboard.press("End");
  await expect(tabs.getByRole("tab", { name: "Offline mail" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Home");
  await expect(general).toHaveAttribute("aria-selected", "true");
  // Update password… from the menu opens the Server tab with the field.
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "More actions for Shop" }).click();
  await page.getByRole("menuitem", { name: "Update password…" }).click();
  await expect(page.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByLabel(/^New password for /)).toBeFocused();
});

test("ux-64: a calendar subscription has General and Subscription tabs only", async ({ page }) => {
  await withAccounts(page);
  await page.addInitScript(() => {
    const o = window.__nomailerStubOverrides as Record<string, unknown>;
    const list = (o.listAccounts as () => unknown[])();
    list.push({ id: 50, name: "Public holidays", username: "", isDefault: false, colour: 5, mail: false, calendar: true, contacts: false, host: "cal.example.test" });
  });
  await page.goto("/?window=settings&page=accounts");
  await expect(rows(page)).toHaveCount(4);
  const sheet = await openDetails(page, "Public holidays");
  await expect(sheet.getByRole("tab")).toHaveText(["General", "Subscription"]);
  await expect(sheet.getByRole("button", { name: "Set as default" })).toHaveCount(0);
  await expect(sheet.getByText("Remove subscription")).toBeVisible();
  await sheet.getByRole("tab", { name: "Subscription" }).click();
  await expect(sheet.getByRole("button", { name: "Refresh now" })).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Change address…" })).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Update password…" })).toHaveCount(0);
});
