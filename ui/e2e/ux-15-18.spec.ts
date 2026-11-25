/**
 * Cards ux-15 and ux-18: Sent and Drafts list whom a message is to, drafts
 * carry a "Draft" label, and a row with a file attached shows a paperclip
 * ("Message list rows: recipients and attachments" in
 * docs/02-architecture.md). Stub bridge data: Sent has two rows, Drafts one,
 * and the first Inbox row and the first Sent row have attachments.
 */
import { expect, test, type Page } from "@playwright/test";

const SENT = "button[data-folder='3']";
const DRAFTS = "button[data-folder='2']";

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const rowWith = (page: Page, subject: string) => page.locator("button.row", { hasText: subject });

test("Sent lists the recipients instead of the sender", async ({ page }) => {
  await openInbox(page);
  await page.locator(SENT).click();
  const budget = rowWith(page, "Warehouse move: budget");
  await expect(budget.locator(".from")).toHaveText("To: Avery Example, Blake Example +2");
  await expect(rowWith(page, "Re: Lunch on Friday").locator(".from")).toHaveText("To: Blake Example");
  // The initials follow the first recipient, not the user.
  await expect(budget.locator(".avatar")).toHaveText("AE");
  await expect(page.locator("button.row .draft")).toHaveCount(0);
});

test("Drafts rows carry a Draft label in the danger colour", async ({ page }) => {
  await openInbox(page);
  await page.locator(DRAFTS).click();
  const row = rowWith(page, "Holiday schedule");
  await expect(row.locator(".from")).toHaveText("Draft To: team@example.test");
  const label = row.locator(".draft");
  await expect(label).toHaveText("Draft");
  const colours = await label.evaluate((el) => {
    const probe = document.createElement("span");
    probe.style.color = "var(--danger)";
    document.body.append(probe);
    const danger = getComputedStyle(probe).color;
    probe.remove();
    return { label: getComputedStyle(el).color, danger };
  });
  expect(colours.label).toBe(colours.danger);
});

test("the Inbox keeps the sender and shows a paperclip on mail with a file", async ({ page }) => {
  await openInbox(page);
  const planning = rowWith(page, "Quarterly planning notes");
  await expect(planning.locator(".from")).toHaveText("Avery Example");
  const clip = planning.getByRole("img", { name: "Has attachments" });
  await expect(clip).toBeVisible();
  await expect(clip).toHaveAttribute("title", "Has attachments");
  // Before the date, in the same span as the flag.
  await expect(planning.locator(".date .clip")).toHaveCount(1);
  await expect(rowWith(page, "Lunch on Friday").locator(".clip")).toHaveCount(0);
  await expect(rowWith(page, "Build report").locator(".clip")).toHaveCount(0);

  await page.locator(SENT).click();
  await expect(rowWith(page, "Warehouse move: budget").getByRole("img", { name: "Has attachments" })).toBeVisible();
  await expect(rowWith(page, "Re: Lunch on Friday").locator(".clip")).toHaveCount(0);
});

test("search results show recipients only for mail in Sent or Drafts", async ({ page }) => {
  await page.addInitScript(() => {
    const avery = { name: "Avery Example", email: "avery@example.test" };
    const pilot = { name: "Pilot", email: "pilot@example.test" };
    const base = { receivedAt: Math.floor(Date.now() / 1000) - 3600, unread: false, flagged: false, preview: null };
    (window as unknown as { __nomailerStubOverrides: Record<string, unknown> }).__nomailerStubOverrides = {
      searchLocal: () => [
        { ...base, id: 11, subject: "Budget from Avery", from: [avery], to: [pilot] },
        { ...base, id: 31, subject: "Budget to Avery", from: [pilot], to: [avery], inSentOrDrafts: true, hasAttachment: true },
        { ...base, id: 41, subject: "Budget draft", from: [pilot], to: [avery], inSentOrDrafts: true, draft: true },
      ],
    };
  });
  await openInbox(page);
  await page.getByRole("searchbox", { name: /Search mail/ }).fill("budget");
  await expect(rowWith(page, "Budget from Avery").locator(".from")).toHaveText("Avery Example");
  await expect(rowWith(page, "Budget to Avery").locator(".from")).toHaveText("To: Avery Example");
  await expect(rowWith(page, "Budget to Avery").getByRole("img", { name: "Has attachments" })).toBeVisible();
  await expect(rowWith(page, "Budget draft").locator(".from")).toHaveText("Draft To: Avery Example");
});
