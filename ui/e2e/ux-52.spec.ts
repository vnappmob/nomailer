/**
 * Card ux-52: a long To list collapses in the message header, in WebKit against
 * the stub bridge. Addresses are synthetic (`example.test`).
 */
import { expect, test } from "@playwright/test";

const MANY = Array.from({ length: 300 }, (_, i) => ({ name: null, email: `person${i + 1}@example.test` }));

test("a message to 300 addresses shows five and expands in place", async ({ page }) => {
  await page.addInitScript((to) => {
    window.__nomailerStubOverrides = {
      loadMessage: (id: unknown) => ({
        subject: "Announcement",
        from: { name: "Sender", email: "sender@example.test" },
        to,
        cc: [],
        date: 1_700_000_000,
        text: "Hello",
        html: "<p>Hello</p>",
        blockedRemote: 0,
        remotePolicy: "ask",
        attachments: [],
        id,
      }),
    };
  }, MANY);
  await page.goto("/");
  await page.locator("button.row").first().click();
  const recipients = page.locator(".recipients").first();
  await expect(recipients).toContainText("person5@example.test");
  await expect(recipients).not.toContainText("person6@example.test");
  const more = recipients.getByRole("button", { name: "Show 295 more recipients in To" });
  await expect(more).toHaveText("and 295 more");
  await expect(more).toHaveAttribute("aria-expanded", "false");

  await more.focus();
  await page.keyboard.press("Enter");
  await expect(recipients).toContainText("person300@example.test");
  const less = recipients.getByRole("button", { name: "Show fewer recipients in To" });
  await expect(less).toHaveText("Show less");
  await expect(less).toHaveAttribute("aria-expanded", "true");
  await expect(less).toBeFocused();

  await page.keyboard.press("Enter");
  await expect(recipients).not.toContainText("person6@example.test");
  await expect(recipients.getByRole("button", { name: "Show 295 more recipients in To" })).toBeFocused();
});
