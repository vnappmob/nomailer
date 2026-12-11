/**
 * Cards ux-71 and ux-79, against the stub bridge with synthetic data: the
 * mailbox space ring at the end of each account header in the folder pane
 * (design reference `mail-acct-quota`, `mail-acct-quota-full`,
 * `mail-acct-head-spec`): the title is the name or, when the name is the
 * address, the address; the ring is orange with a "!" above 80 percent and a
 * red disc above 99; the tooltip is drawn in the top layer.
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
        { id: 2, name: "minh@home.example.test", username: "minh@home.example.test", isDefault: false, colour: 2 },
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


const ring = (page: Page, id: number) => page.locator(`[data-quota-line="${id}"]`);
const head = (page: Page, id: number) => page.locator(`[data-account="${id}"]`);

test("ux-79: one line per account: title, then the ring last; no bar and no small address", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: { used: Math.round(1.2 * GB), limit: 2 * GB, percent: 60, level: "ok" } });
  await page.goto("/");
  await expect(ring(page, 1)).toBeVisible();
  await expect(page.locator(".aq")).toHaveCount(0);
  await expect(page.locator("#pane-folders .address")).toHaveCount(0);
  // The name differs from the address: the title is the name.
  await expect(head(page, 1).locator("[data-account-title]")).toHaveText("Work");
  // The name is the address: the title is the address, once.
  await expect(head(page, 2).locator("[data-account-title]")).toHaveText("minh@home.example.test");
  await expect(head(page, 1)).toHaveAttribute("aria-label", "Work, minh.tran@example.test");
  await expect(head(page, 2)).toHaveAttribute("aria-label", "minh@home.example.test");
  // The ring ends the line, right of the title, in the same column for every account.
  const boxes = await page.evaluate(() =>
    ["1", "2"].map((id) => {
      const h = document.querySelector(`[data-account="${id}"]`) as HTMLElement;
      const t = h.querySelector("[data-account-title]") as HTMLElement;
      const r = document.querySelector(`[data-quota-line="${id}"]`) as HTMLElement;
      return { hr: h.getBoundingClientRect().right, tr: t.getBoundingClientRect().right, rl: r.getBoundingClientRect().left, rr: r.getBoundingClientRect().right, rw: r.getBoundingClientRect().width };
    }),
  );
  for (const b of boxes) {
    expect(b.rw).toBe(16);
    expect(b.rl).toBeGreaterThanOrEqual(b.tr);
    expect(b.rr).toBeLessThanOrEqual(b.hr);
  }
  expect(boxes[0].rr).toBe(boxes[1].rr);
});

test("ux-79: the name's tooltip shows the address on hover and on keyboard focus; none when the title is the address", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  const tip = page.getByRole("tooltip", { includeHidden: true }).filter({ hasText: "minh.tran@example.test" });
  await expect(tip).toBeHidden();
  await head(page, 1).locator("[data-account-title]").hover();
  await expect(tip).toBeVisible();
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await page.keyboard.press("Tab");
  await head(page, 1).focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(head(page, 1)).toBeFocused();
  await expect(tip).toBeVisible();
  // The address as the title has no tooltip of its own (it is not cut).
  await head(page, 2).locator("[data-account-title]").hover();
  await expect(page.getByRole("tooltip").filter({ hasText: "minh@home.example.test" })).toHaveCount(0);
});

test("ux-79: the ring's tooltip shows on hover and on keyboard focus, in the top layer; the name is spoken", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  const r = ring(page, 1);
  const tip = page.getByRole("tooltip", { includeHidden: true }).filter({ hasText: "74% used" });
  await expect(tip).toBeHidden();
  await r.hover();
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText("74% used · 6.9 GB of 9.3 GB");
  expect(await tip.evaluate((el) => el.matches(":popover-open"))).toBe(true);
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await r.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(r).toBeFocused();
  await expect(tip).toBeVisible();
  await expect(r).toHaveAttribute("aria-label", "Mailbox space: 74% used · 6.9 GB of 9.3 GB. Opens account details.");
});

test("ux-79: the ring is its own Tab stop after the header", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  await head(page, 1).focus();
  await page.keyboard.press("Tab");
  await expect(ring(page, 1)).toBeFocused();
});

test("ux-79: no label; orange with a bang above 80 percent, a red disc above 99", async ({ page }) => {
  await withQuotas(page, { 1: WARN, 2: FULL });
  await page.goto("/");
  await expect(ring(page, 1)).toHaveAttribute("data-quota-tone", "warn");
  await expect(ring(page, 2)).toHaveAttribute("data-quota-tone", "over");
  await expect(page.getByText(/Almost full|Mailbox full/)).toHaveCount(0);
  await expect(ring(page, 1)).toHaveAttribute("aria-label", /almost full/);
  await expect(ring(page, 2)).toHaveAttribute("aria-label", /, full\./);
  await expect(ring(page, 1).locator(".qx")).toHaveCount(1);
  await expect(ring(page, 2).locator(".qd")).toHaveCount(1);
  const strokes = await page.evaluate(() => {
    const g = (sel: string) => getComputedStyle(document.querySelector(sel) as Element);
    return [g('[data-quota-line="1"] .qa').stroke, g('[data-quota-line="2"] .qd').fill];
  });
  expect(strokes[0]).not.toEqual(strokes[1]);
});

test("ux-79: the ring shows on a collapsed account too, beside its unread count", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: WARN });
  await page.goto("/");
  await page.locator(`[data-account-twisty="1"]`).click();
  await expect(head(page, 1)).toHaveAttribute("aria-expanded", "false");
  await expect(ring(page, 1)).toBeVisible();
  await expect(ring(page, 2)).toBeVisible();
  await page.locator(`[data-account-twisty="1"]`).click();
  await expect(ring(page, 1)).toBeVisible();
});

test("ux-79: the header's menu turns the ring off and on; off shows nothing, even when full", async ({ page }) => {
  await withQuotas(page, { 1: FULL, 2: OK });
  await page.goto("/");
  await head(page, 1).click({ button: "right" });
  const item = page.getByRole("menuitemcheckbox", { name: "Show mailbox space in the folder pane" });
  await expect(item).toHaveAttribute("aria-checked", "true");
  await item.click();
  await expect(ring(page, 1)).toHaveCount(0);
  await expect(ring(page, 2)).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBe("0");
  await head(page, 1).click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space in the folder pane" })).toHaveAttribute("aria-checked", "false");
  await page.getByRole("menuitemcheckbox", { name: "Show mailbox space in the folder pane" }).click();
  await expect(ring(page, 1)).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBeNull();
});

test("ux-79: a server that reports no quota gets no ring, no room for one and a disabled menu item", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/");
  await expect(ring(page, 1)).toBeVisible();
  await expect(ring(page, 2)).toHaveCount(0);
  await expect(page.locator(".account-row").nth(1)).not.toHaveClass(/has-ring/);
  await head(page, 2).click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space in the folder pane" })).toBeDisabled();
});

test("ux-79: pressing the ring opens Account details of that account", async ({ page }) => {
  await withQuotas(page, { 1: OK, 2: OK });
  await page.goto("/");
  await ring(page, 2).click();
  await expect.poll(() => argsOf(page, "openSettings")).toContainEqual(["details-2"]);
  // The header itself did not toggle.
  await expect(head(page, 2)).toHaveAttribute("aria-expanded", "true");
});

test("ux-79: a long title is cut and the ring stays whole", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([q]) => {
      window.__nomailerStubOverrides = {
        listAccounts: () => [{ id: 1, name: "A very long account name that cannot fit the folder pane", username: "very.long.name@example.test", isDefault: true, colour: 1 }],
        accountQuota: () => q,
      };
    },
    [OK],
  );
  await page.goto("/");
  const t = head(page, 1).locator("[data-account-title]");
  expect(await t.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  await expect(ring(page, 1)).toBeVisible();
  const w = await ring(page, 1).evaluate((el) => el.getBoundingClientRect().width);
  expect(w).toBe(16);
  await t.hover();
  await expect(page.getByRole("tooltip").filter({ hasText: "very.long.name@example.test" })).toBeVisible();
});

test("ux-79: screenshots for review (kept with NOMAILER_E2E_SHOTS)", async ({ page }) => {
  const dir = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env.NOMAILER_E2E_SHOTS;
  for (const scheme of ["light", "dark"] as const) {
    await withQuotas(page, { 1: WARN, 2: OK });
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/");
    await expect(ring(page, 1)).toBeVisible();
    await ring(page, 2).hover();
    if (dir) await page.screenshot({ animations: "disabled", path: `${dir}/ux-79-ring-${scheme}.png` });
    await head(page, 1).locator("[data-account-title]").hover();
    if (dir) await page.screenshot({ animations: "disabled", path: `${dir}/ux-79-name-${scheme}.png` });
    await withQuotas(page, { 1: WARN, 2: FULL });
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/");
    await head(page, 2).click();
    await ring(page, 1).focus();
    if (dir) await page.screenshot({ animations: "disabled", path: `${dir}/ux-79-full-${scheme}.png` });
  }
});

test("ux-79: the Settings toggle has the new label, is on by default and writes the same value", async ({ page }) => {
  await withQuotas(page, { 1: OK });
  await page.goto("/?window=settings#details-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet).toBeVisible();
  const toggle = sheet.getByRole("switch", { name: "Show mailbox space in the folder pane" });
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  expect(await page.evaluate(() => localStorage.getItem("quotaLine:1"))).toBe("0");
});

test("p5-11: a mailbox with no limit shows no ring, and the header's menu item is disabled", async ({ page }) => {
  await withQuotas(page, { 1: { unlimited: true }, 2: OK });
  await page.goto("/");
  await expect(ring(page, 2)).toBeVisible();
  await expect(ring(page, 1)).toHaveCount(0);
  await head(page, 1).click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Show mailbox space in the folder pane" })).toBeDisabled();
});
