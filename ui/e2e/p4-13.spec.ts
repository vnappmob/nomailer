/**
 * Cards p4-13 and p4-15: the Send menu with Send later, undo send, the
 * Scheduled list in the folder pane, and the mailbox quota. Against the stub
 * bridge; the core's behaviour is tested in Rust.
 */
import { openDetails } from "./helpers";
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function composer(page: Page) {
  await page.goto("/?window=composer&draft=100");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.locator("#compose-subject").fill("Quarterly numbers");
}

test("Send later offers presets and sends with the time chosen", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { delayedSendLimit: 2_592_000 };
  });
  await composer(page);
  await page.getByRole("button", { name: "More ways to send" }).click();
  await page.getByRole("menuitem", { name: "Send later…" }).click();
  const dialog = page.getByRole("dialog", { name: "Send later" });
  await expect(dialog).toContainText("even if nomailer is closed");
  await dialog.locator('[data-preset="tomorrow-morning"]').click();
  const before = Date.now();
  await dialog.getByRole("button", { name: "Schedule send" }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [call] = await argsOf(page, "sendDraft");
  const at = call?.[2] as number;
  const when = new Date(at * 1000);
  expect(when.getHours()).toBe(8);
  expect(at * 1000).toBeGreaterThan(before);
  expect(at * 1000 - before).toBeLessThan(2 * 86_400_000);
});

test("without server support the dialog says the app must be running", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "More ways to send" }).click();
  await page.getByRole("menuitem", { name: "Send later…" }).click();
  await expect(page.getByRole("dialog", { name: "Send later" })).toContainText("must be running");
});

test("a custom time in the past is refused", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "More ways to send" }).click();
  await page.getByRole("menuitem", { name: "Send later…" }).click();
  const dialog = page.getByRole("dialog", { name: "Send later" });
  await dialog.locator('[data-preset="custom"]').click();
  const date = dialog.getByRole("combobox", { name: "Send date" });
  await date.fill("2020-01-01");
  await date.press("Tab");
  await expect(dialog.getByRole("alert")).toContainText("at least a minute");
  await expect(dialog.getByRole("button", { name: "Schedule send" })).toBeDisabled();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(0);
});

test("plain Send is immediate, and waits for the undo delay when the setting is on", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  expect((await argsOf(page, "sendDraft"))[0]?.[2] ?? null).toBeNull();

  await page.addInitScript(() => localStorage.setItem("undoSendSeconds", "10"));
  await composer(page);
  const before = Math.floor(Date.now() / 1000);
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const at = (await argsOf(page, "sendDraft"))[0]?.[2] as number;
  expect(at - before).toBeGreaterThanOrEqual(10);
  expect(at - before).toBeLessThanOrEqual(12);
});


test("Scheduled lists a held send and takes it back", async ({ page }) => {
  await page.addInitScript(() => {
    const at = Math.floor(Date.now() / 1000) + 7200;
    window.__nomailerStubOverrides = {
      listOutbox: [
        {
          draftId: 7,
          subject: "Contract",
          to: [{ name: null, email: "avery@example.test" }],
          sending: true,
          failed: false,
          attempts: 0,
          error: null,
          errorKind: null,
          sendAt: at,
          held: true,
          cancelling: false,
        },
      ],
      unscheduleDraft: "queued",
    };
  });
  await page.goto("/");
  const section = page.getByRole("region", { name: "Scheduled" });
  await expect(section).toContainText("Contract");
  await expect(section).toContainText("Scheduled for");
  await expect(section).toContainText("The server holds it");
  await section.getByRole("button", { name: "Cancel send" }).click();
  await expect.poll(() => argsOf(page, "unscheduleDraft")).toEqual([[7]]);
  await expect(page.locator(".toast")).toContainText("Cancelling the scheduled send");
});

test("a send kept by the app says so, and Edit opens the draft at once", async ({ page }) => {
  await page.addInitScript(() => {
    const at = Math.floor(Date.now() / 1000) + 7200;
    window.__nomailerStubOverrides = {
      listOutbox: [
        {
          draftId: 7,
          subject: "Contract",
          to: [],
          sending: true,
          failed: false,
          attempts: 0,
          error: null,
          errorKind: null,
          sendAt: at,
          held: false,
          cancelling: false,
        },
      ],
      unscheduleDraft: "editable",
    };
  });
  await page.goto("/");
  const section = page.getByRole("region", { name: "Scheduled" });
  await expect(section).toContainText("nomailer sends it, so it must be running");
  await section.getByRole("button", { name: "Edit" }).click();
  await expect.poll(() => argsOf(page, "unscheduleDraft")).toEqual([[7]]);
  await expect.poll(() => argsOf(page, "loadDraft")).not.toHaveLength(0);
});

test("the quota shows near the limit and says what to do; none shows nothing", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      accountQuota: { used: 9_500_000_000, limit: 10_000_000_000, percent: 95, level: "near" },
    };
  });
  await page.goto("/");
  const meter = page.locator("[data-quota]").first();
  await expect(meter).toHaveAttribute("data-quota", "near");
  await expect(meter).toContainText("of 9.3 GB used");
  await expect(meter).toContainText("almost full");
});

test("a full mailbox is an error", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      accountQuota: { used: 10_000, limit: 10_000, percent: 100, level: "full" },
    };
  });
  await page.goto("/");
  await expect(page.getByRole("alert").filter({ hasText: "The mailbox is full" })).toBeVisible();
});

test("without a quota nothing is shown", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("button", { name: "New message" }).first()).toBeVisible();
  await expect(page.locator("[data-quota]")).toHaveCount(0);
});

test("Settings shows the quota of an account and the undo send choice", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      accountQuota: { used: 9_500_000_000, limit: 10_000_000_000, percent: 95, level: "near" },
    };
  });
  await page.goto("/?window=settings#accounts");
  await openDetails(page);
  await expect(page.locator("[data-quota-account]").first()).toContainText("of 9.3 GB used (95%)");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "General" }).click();
  await page.getByLabel("Undo send").selectOption("10");
  expect(await page.evaluate(() => localStorage.getItem("undoSendSeconds"))).toBe("10");
});
