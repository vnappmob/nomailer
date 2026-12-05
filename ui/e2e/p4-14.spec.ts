/**
 * Cards p4-14 and p4-23: the composer's receipt options, the read-receipt
 * bar, categories and follow-up flags, in WebKit against the stub bridge
 * (synthetic data only). The core's decisions and keyword changes are
 * tested in Rust.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen } from "./helpers";

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const row = (page: Page, subject: string) => page.locator("li", { has: page.locator("button.row", { hasText: subject }) });

async function start(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

test("the composer's Options keep the receipts asked for in the draft", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const options = page.locator("details.options");
  await options.locator("summary").click();
  await page.getByRole("checkbox", { name: "Request a read receipt" }).check();
  await page.getByRole("checkbox", { name: "Request a delivery receipt" }).check();
  await options.locator("summary").click();
  await expect(options.locator("summary")).toContainText("Receipts requested");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [call] = await argsOf(page, "sendDraft");
  expect((call?.[1] as { receipts: unknown }).receipts).toEqual({ read: true, delivery: true });
});

test("without server support the delivery receipt is disabled with the reason", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { deliveryReceipts: false };
  });
  await page.goto("/?window=composer&draft=100");
  await page.locator("details.options summary").click();
  await expect(page.getByRole("checkbox", { name: "Request a delivery receipt" })).toBeDisabled();
  await expect(page.locator("details.options")).toContainText("Your mail server does not offer delivery receipts.");
  await expect(page.getByRole("checkbox", { name: "Request a read receipt" })).toBeEnabled();
});

test("the read-receipt bar sends a receipt or not, and goes away", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { receiptState: { state: "ask", to: ["sam@example.test"], elsewhere: false } };
  });
  await start(page);
  await page.locator("button.row", { hasText: "Lunch on Friday" }).click();
  const bar = page.getByRole("region", { name: "Read receipt" });
  await expect(bar).toContainText("The sender asked to be notified when you read this message.");
  await expect(bar).toContainText("The receipt goes to sam@example.test.");
  await expect.poll(async () => (await argsOf(page, "receiptState"))[0]).toEqual([12, "ask", false]);
  await bar.getByRole("button", { name: "Send receipt" }).click();
  await expect(bar).toBeHidden();
  await expect.poll(() => argsOf(page, "answerReceipt")).toEqual([[12, true]]);

  await page.locator("button.row", { hasText: "Build report" }).click();
  await expect(bar).toBeVisible();
  await bar.getByRole("button", { name: "Don't send" }).click();
  await expect(bar).toBeHidden();
  await expect.poll(() => argsOf(page, "answerReceipt")).toEqual([
    [12, true],
    [13, false],
  ]);
});

test("the read-receipt bar warns when the receipt would not go to the sender", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      receiptState: { state: "ask", to: ["tracker@other.example"], elsewhere: true },
    };
  });
  await start(page);
  await page.locator("button.row", { hasText: "Lunch on Friday" }).click();
  const bar = page.getByRole("region", { name: "Read receipt" });
  await expect(bar).toHaveText(
    /This message asks for a read receipt to tracker@other\.example, which is not the sender's address\./,
  );
  await expect(bar).toHaveClass(/warn/);
  await expect(bar.getByRole("button", { name: "Send receipt" })).toBeVisible();
});

test("a report shows its lines above the message", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      reportSummary: { kind: "delivery", lines: [{ status: "failed", text: "Delivery to casey@example.test failed (5.1.1)", at: null }] },
    };
  });
  await start(page);
  await page.locator("button.row", { hasText: "Build report" }).click();
  await expect(page.getByRole("list", { name: "Delivery report" })).toContainText("Delivery to casey@example.test failed (5.1.1)");
});

test("a category chosen in the context menu shows as a dot on the row and a chip in the reading pane", async ({ page }) => {
  await start(page);
  await page.locator("button.row", { hasText: "Build report" }).click();
  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Categorize" }).click();
  const menu = page.getByRole("menu", { name: "Categorize" });
  await expect(menu.getByRole("menuitemcheckbox", { name: "Customers" })).toHaveAttribute("aria-checked", "false");
  await menu.getByRole("menuitem", { name: "All categories…" }).click();
  const dialog = page.getByRole("dialog", { name: "Categories" });
  await expect(dialog.getByLabel("Name of Project X")).toHaveValue("Project X");
  await dialog.getByRole("button", { name: "Done" }).click();

  await page.getByRole("button", { name: "Categorize" }).click();
  await expect(page.getByRole("menuitemcheckbox", { name: "Project X" })).toHaveAttribute("aria-checked", "false");
  await page.getByRole("menuitemcheckbox", { name: "Project X" }).click();
  await expect.poll(() => argsOf(page, "setCategory")).toEqual([[13, "Project X", true]]);
  await expect(row(page, "Build report").locator(".dots .dot")).toHaveCount(1);
  await expect(row(page, "Build report").locator(".dots")).toHaveAttribute("title", "Project X");
  await expect(page.getByRole("list", { name: "Categories" }).first()).toContainText("Project X");

  await page.locator("button.row", { hasText: "Build report" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Categorize" }).click();
  await expect(page.getByRole("menuitemcheckbox", { name: "Project X" })).toHaveAttribute("aria-checked", "true");
});

test("follow up Tomorrow shows the due date on the row", async ({ page }) => {
  await start(page);
  await page.locator("button.row", { hasText: "Quarterly planning notes" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Follow up" }).click();
  await page.getByRole("menu", { name: "Follow up" }).getByRole("menuitem", { name: "Tomorrow" }).click();
  await expect.poll(async () => (await argsOf(page, "setFollowUp")).length).toBe(1);
  const [call] = await argsOf(page, "setFollowUp");
  expect(call?.[0]).toBe(11);
  expect(call?.[1]).toEqual({ kind: "tomorrow" });
  expect((call?.[2] as { reminders: boolean }).reminders).toBe(true);
  await expect(row(page, "Quarterly planning notes").locator(".due")).toHaveText("Due tomorrow");

  await page.locator("button.row", { hasText: "Quarterly planning notes" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Follow up" }).click();
  await page.getByRole("menuitem", { name: "Mark complete" }).click();
  await expect(row(page, "Quarterly planning notes").locator(".done")).toBeVisible();
  await expect(row(page, "Quarterly planning notes").locator(".due")).toHaveCount(0);
});
