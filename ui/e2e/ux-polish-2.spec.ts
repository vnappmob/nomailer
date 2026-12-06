/**
 * Card ux-02: the second UX polish pass, checked in WebKit against the stub
 * bridge. Each test names the finding it covers (F21 to F33 from the ux-01
 * audit, N for findings of this pass's own audit).
 */
import { expect, test, type Page } from "@playwright/test";

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

async function openContacts(page: Page) {
  await openInbox(page);
  await page.getByRole("button", { name: "Contacts" }).first().click();
  await expect(page.getByText("Avery Example").first()).toBeVisible();
}

test("F21: mail without fonts of its own reads in sans-serif with a margin", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  const frame = page.frameLocator("iframe.body");
  await expect(frame.locator("body")).toContainText("The agenda for next week");
  const style = await frame.locator("body").evaluate((b) => {
    const s = getComputedStyle(b);
    return { font: s.fontFamily, margin: s.marginLeft, top: s.marginTop };
  });
  expect(style.font).toContain("sans-serif");
  expect(style.font.toLowerCase()).not.toMatch(/^"?times/);
  expect(style.margin).toBe("28px");
  expect(style.top).toBe("24px");
});

test("F22: an inline reply names the message and puts the original in the body", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click();
  await page.getByRole("button", { name: /^Reply$/ }).first().click();
  const composer = page.locator("section.composer");
  await expect(composer.locator(".heading")).toHaveText(/Replying to\s*Quarterly planning notes/);
  // ux-91 (D89): a simple original sits in the editor after a From / Sent block, with no frame.
  await expect(composer.getByText("Sent below your message:")).toHaveCount(0);
  await expect(composer.locator(".ProseMirror hr")).toHaveCount(1);
  await expect(composer.locator(".ProseMirror")).toContainText("Sent:");
  await expect(composer.locator("iframe.quote")).toHaveCount(0);
});

test("F23: at the weekend Work week opens on the coming week", async ({ page }) => {
  // Saturday 21 November 2026, mid-morning.
  await page.clock.install({ time: new Date(2026, 10, 21, 10, 0) });
  await page.addInitScript(() => localStorage.setItem("calendarView", "workweek"));
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  // The heading's format follows the locale ("23 – 27 November 2026", "23 – November 27, 2026").
  const heading = page.locator("main h2, section h2").filter({ hasText: /2026/ }).first();
  await expect(heading).toHaveText(/^23\b.*\b27\b/);
  // Day holds today; going back to Work week returns to the coming week.
  await page.getByRole("button", { name: /^Day/ }).first().click();
  await expect(heading).toHaveText(/21/);
  await page.getByRole("button", { name: /^Work week/ }).first().click();
  await expect(heading).toHaveText(/^23\b.*\b27\b/);
});

test("F24: Contacts heads the list with the account, and groups use the contacts icon", async ({ page }) => {
  await openContacts(page);
  await expect(page.locator("h2").filter({ hasText: "Test account" }).first()).toHaveText(/Contacts\s*Test account · 4/);
  const group = page.getByRole("button", { name: /Project team/ });
  await expect(group.locator("svg path").first()).toHaveAttribute("d", /M1\.5 13\.5/);
  await page.getByText("Avery Example").first().click();
  await expect(page.getByText("Planning lead · Example Works").first()).toBeVisible();
  await expect(page.getByText("Test account · Contacts").first()).toBeVisible();
  await group.click();
  await expect(page.getByText("Casey Sample").first()).toBeVisible();
});

test("F25: search filter pills are as wide as their text and show the choice", async ({ page }) => {
  await openInbox(page);
  const search = page.getByLabel("Search mail, calendar and contacts");
  await search.fill("planning");
  await search.press("Enter");
  const filters = page.getByRole("group", { name: "Search filters" });
  const date = filters.locator("label.chip.pick").filter({ hasText: "Date" });
  await expect(date).toBeVisible();
  expect((await date.boundingBox())!.width).toBeLessThan(90);
  await expect(filters.getByText("From", { exact: true })).toBeVisible();
  await filters.getByLabel("Date").selectOption("week");
  await expect(filters.locator("label.chip.pick").filter({ hasText: "Past 7 days" })).toHaveClass(/on/);
  // All pills share one height.
  const heights = await filters.locator(".chip").evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().height)));
  expect(heights.join(",")).toBe(heights.map(() => heights[0]).join(","));
});

test("F26: the Settings page is one centred column at 1280 px", async ({ page }) => {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "General" }).click();
  const main = (await page.locator("main.page").boundingBox())!;
  const card = (await page.locator("main.page h1").boundingBox())!;
  const left = card.x - main.x;
  const column = await page.locator("main.page > *").first().evaluate((e) => e.getBoundingClientRect().width);
  const right = main.x + main.width - (card.x + column);
  expect(Math.abs(left - right)).toBeLessThan(24);
});

test("F27: the empty Reminders window has an empty state", async ({ page }) => {
  await page.goto("/?window=reminders");
  const empty = page.getByRole("status").filter({ hasText: "No reminders are due" });
  await expect(empty).toBeVisible();
  await expect(empty.locator("svg")).toBeVisible();
});

test("F29: the status bar is 24 px high", async ({ page }) => {
  await openInbox(page);
  expect((await page.locator("footer.status").boundingBox())!.height).toBe(24);
});

test("F32: a new event does not repeat 'New event' under the title", async ({ page }) => {
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /New event/ }).first().click();
  const dialog = page.getByRole("dialog", { name: "New event" });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator(".kicker")).toHaveCount(0);
});

test("F33: a loading list shows skeleton rows, not an empty folder", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listEmails: () => new Promise(() => {}),
      listConversations: () => new Promise(() => {}),
    };
  });
  await page.goto("/");
  const skeleton = page.getByRole("status", { name: "Loading messages" });
  await expect(skeleton).toBeVisible();
  await expect(page.getByText("Nothing in Inbox")).toHaveCount(0);
  const rows = skeleton.locator(".row");
  expect((await rows.first().boundingBox())!.height).toBe(56);
});

test("N1: the composer's From row is ruled across the field too", async ({ page }) => {
  await page.goto("/?window=composer&draft=100");
  const from = page.locator("section.composer .fields select");
  await expect(from).toBeVisible();
  expect(await from.evaluate((e) => getComputedStyle(e).borderBottomWidth)).toBe("1px");
});

test("N2: the manual server form reads as titled sections with plain copy", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { listAccounts: [] };
  });
  await page.goto("/");
  await expect(page.getByText("NoMailer finds the server for you.")).toBeVisible();
  await page.getByText("Advanced").first().click();
  await page.getByText("IMAP and SMTP servers").click();
  await expect(page.getByText("then your provider's server settings.")).toBeVisible();
  await expect(page.getByLabel("User name")).toHaveAttribute("placeholder", "Same as the email address");
  const fieldset = page.locator("fieldset.server").first();
  expect(await fieldset.evaluate((e) => getComputedStyle(e).borderTopStyle)).toBe("none");
  const port = page.getByLabel("Port").first();
  expect(await port.evaluate((e) => getComputedStyle(e).appearance)).toBe("textfield");
});
