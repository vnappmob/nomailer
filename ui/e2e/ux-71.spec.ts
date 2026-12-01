/**
 * Card ux-71, against the stub bridge with synthetic data: the mailbox space
 * line under each account name in the folder pane (design reference
 * `mail-quota`, `acct-pane`), with the founder's rule for a nearly full
 * mailbox: no label, orange above 80 percent, red above 99.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

type Q = { used: number; limit: number; percent: number; level: "ok" | "near" | "full" } | { unlimited: true } | null;
// Sizes are read in binary units (KB = 1024): 6.9 GB of 9.3 GB.
const GB = 1024 ** 3;
const OK: Q = { used: Math.round(6.9 * GB), limit: Math.round(9.3 * GB), percent: 74, level: "ok" };
const WARN: Q = { used: Math.round(8.8 * GB), limit: Math.round(9.3 * GB), percent: 94, level: "near" };
const FULL: Q = { used: Math.round(9.3 * GB), limit: Math.round(9.3 * GB), percent: 100, level: "full" };

async function withQuotas(page: Page, byAccount: Record<number, Q>) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([quotas]) => {
      const list = [
        { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
      ];
      window.__nomailerStubOverrides = {
        listAccounts: () => list,
        accountQuota: (id: unknown) => (quotas as Record<string, unknown>)[String(id)] ?? null,
      };
    },
    [byAccount],
  );
}

const line = (page: Page, id: number) => page.locator(`[data-quota-line="${id}"]`);

test("ux-71: a line under each account name, above its Inbox; the old meter is gone", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: { used: Math.round(1.2 * GB), limit: 2 * GB, percent: 60, level: "ok" } });
  await page.goto("/");
  await expect(line(page, 1)).toBeVisible();
  // Only the total sits on the line; the used part is the bar's length and the tooltip's.
  await expect(line(page, 1).locator(".aq-total")).toHaveText("9.3 GB");
  await expect(line(page, 2).locator(".aq-total")).toHaveText("2.0 GB");
  await expect(line(page, 1)).toHaveAttribute("data-quota-tone", "ok");
  // Directly under the header, before the first folder.
  const order = await page.evaluate(() => {
    const head = document.querySelector('[data-account="1"]') as HTMLElement;
    const aq = head.nextElementSibling as HTMLElement;
    const list = aq.nextElementSibling as HTMLElement;
    return [aq.hasAttribute("data-quota-line"), list.tagName, list.querySelector("[data-folder]")?.textContent?.includes("Inbox")];
  });
  expect(order).toEqual([true, "UL", true]);
  await expect(page.locator("[data-quota]")).toHaveCount(0);
  await expect(page.getByText("of 9.3 GB used")).toHaveCount(0);
});

test("ux-71: screenshots for review (kept with NOMAILER_E2E_SHOTS)", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: WARN });
  await page.goto("/");
  await expect(line(page, 1)).toBeVisible();
  await line(page, 1).hover();
  const dir = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env.NOMAILER_E2E_SHOTS;
  if (dir) await page.screenshot({ animations: "disabled", path: `${dir}/ux-71-line.png` });
});

test("ux-71: the tooltip shows on hover and on keyboard focus; the name is spoken", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  const l = line(page, 1);
  const tip = l.getByRole("tooltip", { includeHidden: true });
  await expect(tip).toBeHidden();
  await l.hover();
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText("74% used · 6.9 GB of 9.3 GB");
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await l.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(l).toBeFocused();
  await expect(tip).toBeVisible();
  await expect(l).toHaveAttribute("aria-label", "Mailbox space: 74% used · 6.9 GB of 9.3 GB. Opens account details.");
});

test("ux-71: no label; orange above 80 percent, red above 99", async ({ page }) => {
  await withQuotas(page, { 1: WARN, 2: FULL });
  await page.goto("/");
  await expect(line(page, 1)).toHaveAttribute("data-quota-tone", "warn");
  await expect(line(page, 2)).toHaveAttribute("data-quota-tone", "over");
  await expect(line(page, 1).locator(".aq-total")).toHaveText("9.3 GB");
  await expect(page.getByText(/Almost full|Mailbox full/)).toHaveCount(0);
  await expect(line(page, 1)).toHaveAttribute("aria-label", /almost full/);
  await expect(line(page, 2)).toHaveAttribute("aria-label", /, full\./);
  const colours = await page.evaluate(() =>
    ["1", "2"].map((id) => getComputedStyle(document.querySelector(`[data-quota-line="${id}"] .aq-bar i`) as Element).backgroundColor),
  );
  expect(colours[0]).not.toEqual(colours[1]);
});

test("ux-71: the line collapses with its account, except above 80 percent", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: WARN });
  await page.goto("/");
  await expect(line(page, 1)).toBeVisible();
  await expect(line(page, 2)).toBeVisible();
  await page.locator('[data-account="1"]').click();
  await page.locator('[data-account="2"]').click();
  await expect(page.locator('[data-account="1"]')).toHaveAttribute("aria-expanded", "false");
  await expect(line(page, 1)).toHaveCount(0);
  await expect(line(page, 2)).toBeVisible();
  await page.locator('[data-account="1"]').click();
  await expect(line(page, 1)).toBeVisible();
});

test("ux-71: the header's menu turns the line off and on; off shows nothing, even when full", async ({ page }) => {
  await withQuotas(page, { 1: FULL, 2: OK });
  await page.goto("/");
  await page.locator('[data-account="1"]').click({ button: "right" });
  const item = page.getByRole("menuitemcheckbox", { name: "Show mailbox space" });
  await expect(item).toHaveAttribute("aria-checked", "true");
  await item.click();
  await expect(line(page, 1)).toHaveCount(0);
  await expect(line(page, 2)).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBe("0");
  await page.locator('[data-account="1"]').click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space" })).toHaveAttribute("aria-checked", "false");
  await page.getByRole("menuitemcheckbox", { name: "Show mailbox space" }).click();
  await expect(line(page, 1)).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBeNull();
});

test("ux-71: a server that reports no quota gets no line and a disabled menu item", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  await expect(line(page, 1)).toBeVisible();
  await expect(line(page, 2)).toHaveCount(0);
  await page.locator('[data-account="2"]').click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space" })).toBeDisabled();
});

test("ux-71: clicking the line opens Account details of that account", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: OK });
  await page.goto("/");
  await line(page, 2).click();
  await expect.poll(() => argsOf(page, "openSettings")).toContainEqual(["details-2"]);
});

test("ux-71: the Settings toggle is shown, on by default, and writes the same value", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/?window=settings#details-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet).toBeVisible();
  const toggle = sheet.getByRole("switch", { name: "Show mailbox space under the account name" });
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBe("0");
});

test("p5-11: a mailbox with no limit shows no line, and the header's menu item is disabled", async ({ page }) => {
  await withQuotas(page, { 1: { unlimited: true }, 2: OK });
  await page.goto("/");
  await expect(line(page, 2)).toBeVisible();
  await expect(line(page, 1)).toHaveCount(0);
  await page.locator('[data-account="1"]').click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space" })).toBeDisabled();
});
