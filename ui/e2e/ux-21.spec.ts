/**
 * Card ux-21: message importance. The list marks High (a red exclamation
 * mark) and Low (a down arrow) with an accessible label, the reading pane
 * says it in the message header, and the composer's Options set it and keep
 * it on the draft ("Message importance" in docs/06-design-system.md). Stub
 * bridge data: the first Inbox row is High, the third is Low. Which header
 * fields carry importance is tested in Rust.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const rowWith = (page: Page, subject: string) => page.locator("button.row", { hasText: subject });

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

test("the list marks High and Low importance and leaves normal mail alone", async ({ page }) => {
  await openInbox(page);
  const high = rowWith(page, "Quarterly planning notes").getByRole("img", { name: "High importance" });
  await expect(high).toBeVisible();
  await expect(high).toHaveAttribute("title", "High importance");
  const low = rowWith(page, "Build report").getByRole("img", { name: "Low importance" });
  await expect(low).toBeVisible();
  await expect(rowWith(page, "Lunch on Friday").locator(".importance")).toHaveCount(0);
  // Before the paperclip, in the same cluster as the date.
  await expect(rowWith(page, "Quarterly planning notes").locator(".date .importance + .clip")).toHaveCount(1);
  // High is red, Low is quiet.
  const colours = await page.evaluate(() => {
    const probe = (token: string) => {
      const el = document.createElement("span");
      el.style.color = `var(${token})`;
      document.body.append(el);
      const c = getComputedStyle(el).color;
      el.remove();
      return c;
    };
    const of = (subject: string) =>
      getComputedStyle(
        [...document.querySelectorAll("button.row")].find((r) => r.textContent?.includes(subject))!.querySelector(".importance")!,
      ).color;
    return {
      high: of("Quarterly planning notes"),
      low: of("Build report"),
      danger: probe("--danger"),
      tertiary: probe("--text-tertiary"),
    };
  });
  expect(colours.high).toBe(colours.danger);
  expect(colours.low).toBe(colours.tertiary);
});

test("the reading pane's message header says when the sender marked the message", async ({ page }) => {
  await openInbox(page);
  await rowWith(page, "Quarterly planning notes").click();
  const header = page.locator(".message-head");
  await expect(header.getByRole("img", { name: "High importance" })).toBeVisible();
  await expect(header).toContainText("High importance");
  await rowWith(page, "Lunch on Friday").click();
  await expect(page.locator(".message-head")).toBeVisible();
  await expect(page.locator(".message-head .importance")).toHaveCount(0);
  await rowWith(page, "Build report").click();
  await expect(page.locator(".message-head").getByRole("img", { name: "Low importance" })).toBeVisible();
});

test("the composer's Options set the importance, say so when closed, and send it", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const options = page.locator("details.options");
  await options.locator("summary").click();
  const select = page.getByLabel("Importance");
  await expect(select).toHaveValue("normal");
  await expect(select.locator("option")).toHaveText(["High", "Normal", "Low"]);
  await select.selectOption("high");
  await options.locator("summary").click();
  await expect(options.locator("summary")).toContainText("High importance");
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.getByRole("button", { name: /^Send/ }).first().click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [call] = await argsOf(page, "sendDraft");
  expect((call?.[1] as { importance: string }).importance).toBe("high");
});

test("a draft keeps its importance when it is opened again, and Normal says nothing", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      loadDraft: () => ({
        id: 100,
        accountId: 1,
        identityId: 1,
        to: "",
        cc: "",
        bcc: "",
        subject: "Kept",
        bodyHtml: "",
        quote: null,
        sending: false,
        importance: "low",
      }),
    };
  });
  await page.goto("/?window=composer&draft=100");
  const options = page.locator("details.options");
  await expect(options.locator("summary")).toContainText("Low importance");
  await options.locator("summary").click();
  await expect(page.getByLabel("Importance")).toHaveValue("low");
  await page.getByLabel("Importance").selectOption("normal");
  await options.locator("summary").click();
  await expect(options.locator("summary")).not.toContainText("importance");
  await page.locator("#compose-subject").fill("Kept again");
  // The autosave runs five seconds after the last change.
  await expect.poll(async () => (await argsOf(page, "saveDraft")).length, { timeout: 15_000 }).toBeGreaterThan(0);
  const saves = await argsOf(page, "saveDraft");
  expect((saves[saves.length - 1]?.[1] as { importance: string }).importance).toBe("normal");
});
