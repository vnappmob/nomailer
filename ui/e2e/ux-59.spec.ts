/**
 * Card ux-59: Unsubscribe in the message header. The stub bridge plays the
 * shell: `loadMessage` answers with the action the shell offers (none for
 * junk mail or a message without list fields, which the shell decides) and
 * `unsubscribe` records the confirmed kind. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const unsubscribes = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "unsubscribe").map((c) => c.args),
  );

/** Messages 11 (one-click), 13 (mail) and 9002 (page) offer Unsubscribe; others do not. */
async function open(page: Page, options: { failMail?: boolean; conversation?: boolean } = {}) {
  await page.addInitScript((o) => {
    if (o.conversation) window.__nomailerStubConversation = { size: 2, unread: [] };
    const offers: Record<number, unknown> = {
      11: { kind: "oneClick", domain: "list.example.test" },
      13: { kind: "mail", domain: "example.test", to: "leave@example.test", subject: "unsubscribe builds", body: "unsubscribe builds-list" },
      9002: { kind: "page", domain: "u.example.net" },
    };
    window.__nomailerStubOverrides = {
      loadMessage: (id: unknown) => {
        const email = Number(id);
        return {
          subject: `Message ${email}`,
          from: [{ name: "News Example", email: "news@example.test" }],
          to: [{ name: null, email: "pilot@example.test" }],
          cc: [],
          date: 1_700_000_000,
          text: "Hello",
          html: null,
          blockedRemote: 0,
          remotePolicy: "ask",
          attachments: [],
          unsubscribe: offers[email] ?? null,
        };
      },
      unsubscribe: (_id: unknown, kind: unknown) => {
        if (o.failMail && kind === "mail") throw { kind: "network", message: "The list's server could not be reached." };
        return undefined;
      },
    };
  }, options);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const button = (page: Page) => page.getByRole("button", { name: "Unsubscribe", exact: true });
const dialog = (page: Page) => page.getByRole("dialog");

test("one-click: the button after the sender asks first, then sends and says so", async ({ page }) => {
  await open(page);
  await page.locator("button.row", { hasText: "Quarterly planning notes" }).click();
  await expect(button(page)).toBeVisible();
  // The button sits on the sender line.
  await expect(page.locator(".message-head .from").getByRole("button", { name: "Unsubscribe", exact: true })).toBeVisible();

  await button(page).click();
  await expect(dialog(page).getByRole("heading")).toHaveText("Unsubscribe from list.example.test?");
  await expect(dialog(page)).toContainText("No cookies or sign-in details");
  // The sender is news@example.test: list.example.test is under its domain, so no warning.
  await expect(dialog(page)).not.toContainText("not the sender's domain");
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await unsubscribes(page)).toEqual([]);

  await button(page).click();
  await dialog(page).getByRole("button", { name: "Unsubscribe" }).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await unsubscribes(page)).toEqual([[11, "oneClick", "list.example.test"]]);
  await expect(page.getByRole("status").filter({ hasText: "Unsubscribe request sent" })).toBeVisible();
  await expect(button(page)).toHaveCount(0);
});

test("no button for a message the shell offers nothing for", async ({ page }) => {
  await open(page);
  await page.locator("button.row", { hasText: "Lunch on Friday" }).click();
  await expect(page.locator(".message-head")).toBeVisible();
  await expect(button(page)).toHaveCount(0);
});

test("mail: the dialog names the address and subject; a failure stays in the dialog", async ({ page }) => {
  await open(page, { failMail: true });
  await page.locator("button.row", { hasText: "Build report" }).click();
  await button(page).click();
  await expect(dialog(page)).toContainText('"unsubscribe builds" to leave@example.test');
  // The body to be sent is shown as it is.
  await expect(dialog(page).locator("pre.detail")).toHaveText("unsubscribe builds-list");
  await dialog(page).getByRole("button", { name: "Send message" }).click();
  await expect(dialog(page).getByRole("alert")).toHaveText("The list's server could not be reached.");
  expect(await unsubscribes(page)).toEqual([[13, "mail", "example.test"]]);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(button(page)).toBeVisible();
});

test("page: offered in a conversation card, which stays open", async ({ page }) => {
  await open(page, { conversation: true });
  await page.locator("button.row").first().click();
  const card = page.locator(".message-head", { has: button(page) });
  await expect(card).toHaveCount(1);
  await button(page).click();
  await expect(dialog(page)).toContainText("opens in your browser");
  // The page is on another domain than the sender's, which the text says.
  await expect(dialog(page)).toContainText("This is not the sender's domain");
  await dialog(page).getByRole("button", { name: "Open page" }).click();
  expect(await unsubscribes(page)).toEqual([[9002, "page", "u.example.net"]]);
  await expect(page.getByRole("status").filter({ hasText: "Unsubscribe page opened" })).toBeVisible();
});
