/**
 * Card ux-63: Add account in Settings is a modal sheet over the Accounts page
 * (design reference "settings-add-account", "settings-add-manual"). Layout
 * only: the form, discovery and sign-in are the ones the first-run page uses.
 */
import { expect, test, type Page } from "@playwright/test";

async function argsOf(page: Page, method: string): Promise<unknown[][]> {
  return page.evaluate(
    (name) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === name).map((c) => c.args),
    method,
  );
}

async function foundServer(page: Page) {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      discoverServer: () => ({
        sessionUrl: "https://mail.example.test/jmap/session",
        host: "mail.example.test",
        via: "your email domain's settings",
        protocol: "jmap",
        username: null,
        servers: [{ role: "jmap", host: "mail.example.test", port: 443, security: "tls" }],
      }),
    };
  });
}

async function open(page: Page) {
  await page.goto("/?window=settings&page=accounts");
  await page.locator("[data-add-account]").click();
  return page.getByRole("dialog", { name: "Add your email account" });
}

test("ux-63: Add account opens as a modal sheet with header, body and footer", async ({ page }) => {
  const sheet = await open(page);
  await expect(sheet).toBeVisible();
  await expect(sheet.getByText("Add account · step 1 of 2")).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Close" })).toBeVisible();
  await expect(sheet.getByLabel("Email address")).toBeFocused();
  const footer = sheet.locator(".sft");
  await expect(footer.getByRole("button", { name: "Cancel" })).toBeVisible();
  await expect(footer.getByRole("button", { name: "Continue" })).toBeVisible();
  const [hd, ft] = await Promise.all([sheet.locator(".hd").boundingBox(), footer.boundingBox()]);
  expect(hd!.y).toBeLessThan(ft!.y);
  const box = (await sheet.boundingBox())!;
  const vp = page.viewportSize()!;
  expect(Math.abs(box.x + box.width / 2 - vp.width / 2)).toBeLessThan(4);
  expect(await page.evaluate(() => getComputedStyle(document.body).overflow)).toBe("hidden");
  await page.screenshot({ path: "test-results/ux-63-sheet-step1.png" });
});

test("ux-63: Escape closes the sheet and the focus returns to Add account", async ({ page }) => {
  const sheet = await open(page);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  await expect(page.locator("[data-add-account]")).toBeFocused();
  expect(await page.evaluate(() => getComputedStyle(document.body).overflow)).not.toBe("hidden");
});

test("ux-63: the close button and Cancel close it, and Tab stays inside", async ({ page }) => {
  let sheet = await open(page);
  await sheet.getByRole("button", { name: "Close" }).click();
  await expect(sheet).toHaveCount(0);
  await expect(page.locator("[data-add-account]")).toBeFocused();

  sheet = await open(page);
  for (const key of ["Tab", "Shift+Tab"]) {
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press(key);
      expect(await page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"))).toBe(true);
    }
  }
  await sheet.getByRole("button", { name: "Cancel" }).click();
  await expect(sheet).toHaveCount(0);
});

test("ux-63: still adds an account from the sheet", async ({ page }) => {
  await foundServer(page);
  const sheet = await open(page);
  await sheet.getByLabel("Email address").fill("someone@example.test");
  await sheet.getByLabel("Password").fill("synthetic");
  await sheet.getByRole("button", { name: "Continue" }).click();
  const step2 = page.getByRole("dialog", { name: "Connect to your server" });
  await expect(step2).toBeVisible();
  await expect(step2.getByText("Add account · step 2 of 2")).toBeVisible();
  await expect(step2.getByRole("region", { name: "Server found for someone@example.test" })).toBeVisible();
  await page.screenshot({ path: "test-results/ux-63-sheet-step2.png" });
  await step2.getByRole("button", { name: "Connect", exact: true }).click();
  await expect.poll(() => argsOf(page, "addAccount")).toEqual([
    ["https://mail.example.test/jmap/session", "someone@example.test", "synthetic"],
  ]);
  await expect(page.getByRole("dialog", { name: "Connect to your server" })).toHaveCount(0);
});

test("ux-63: manual setup shows its own step line", async ({ page }) => {
  const sheet = await open(page);
  await sheet.getByText("Advanced").click();
  await sheet.getByText("JMAP server address").click();
  const manual = page.getByRole("dialog", { name: "Enter your server details" });
  await expect(manual.getByText("Add account · manual setup")).toBeVisible();
  await expect(manual.getByRole("textbox", { name: "Server address" })).toBeVisible();
});
