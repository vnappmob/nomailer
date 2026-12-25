/**
 * Card ux-50: the reading pane for a multiple selection shows the message
 * added last in full and the other selected messages as a stack of cards
 * ("Selection pane" in docs/06-design-system.md). Only the shown message's
 * body is read, and it is not marked as read.
 */
import { expect, test, type Page } from "@playwright/test";
import { expectMessageSandbox } from "./sandbox";

type Recorded = { method: string; args: unknown[] };

async function nineRows(page: Page) {
  await page.addInitScript(() => {
    const now = Math.floor(Date.now() / 1000);
    const rows = Array.from({ length: 9 }, (_, i) => ({
      id: 100 + i,
      subject: `Synthetic subject ${i}`,
      from: [{ name: `Sender ${i}`, email: `sender${i}@example.test` }],
      receivedAt: now - i * 3600,
      unread: i % 2 === 0,
      flagged: i === 3,
      preview: `Preview ${i}`,
      ...(i === 2 ? { count: 3, unreadCount: 1 } : {}),
    }));
    const list = (box: unknown, offset: unknown) => (Number(box) === 1 && Number(offset) === 0 ? rows : []);
    window.__nomailerStubOverrides = {
      listConversations: list,
      listEmails: list,
      listConversation: (id: unknown) => rows.filter((r) => r.id === Number(id)),
      loadMessage: (id: unknown) => {
        const r = rows.find((x) => x.id === Number(id)) ?? rows[0]!;
        return {
          subject: r.subject,
          from: r.from,
          to: [{ name: "Pilot", email: "pilot@example.test" }],
          cc: [],
          date: r.receivedAt,
          text: `Body of message ${r.id}`,
          html: `<!doctype html><html><body><p>Body of message ${r.id}</p></body></html>`,
          blockedRemote: 0,
          remotePolicy: "ask",
          attachments: [],
        };
      },
    };
  });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const loads = (page: Page) =>
  page.evaluate(() => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "loadMessage").map((c) => c.args[0]));
const writes = (page: Page) =>
  page.evaluate(() => (window.__nomailerStub?.calls as Recorded[]).filter((c) => /^set(Read|Seen)|Read$/.test(c.method)).length);

test("the message added last is shown in full, the others are stacked above it", async ({ page }) => {
  await nineRows(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await rows.nth(4).click({ modifiers: ["ControlOrMeta"] });
  await rows.nth(1).click({ modifiers: ["ControlOrMeta"] });
  const pane = page.locator(".summary");
  await expect(pane.getByRole("heading", { name: "3 messages selected" })).toBeVisible();
  // Row 1 was added last, although it is above row 4 in the list.
  const shown = pane.getByRole("region", { name: "Selected message: Synthetic subject 1" });
  await expect(shown).toBeVisible();
  await expect(shown.frameLocator("iframe.body").getByText("Body of message 101")).toBeVisible();
  await expectMessageSandbox(shown.locator("iframe.body"));
  const stack = pane.getByRole("list", { name: "Other selected messages" });
  await expect(stack.getByRole("button")).toHaveCount(2);
  await expect(stack.getByRole("button").nth(0)).toHaveAccessibleName(/^Show Sender 0, Synthetic subject 0, /);
  await expect(stack.getByRole("button").nth(1)).toHaveAccessibleName(/^Show Sender 4, Synthetic subject 4, /);
});

test("a stacked card becomes the shown message and takes the focus; the selection stays", async ({ page }) => {
  await nineRows(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ["Shift"] });
  const pane = page.locator(".summary");
  await expect(pane.getByRole("region", { name: "Selected message: Synthetic subject 2" })).toBeVisible();
  // A conversation row shows its newest message.
  await expect(pane.getByText("Newest of 3 messages in this conversation")).toBeVisible();
  await pane.getByRole("button", { name: /^Show Sender 0,/ }).click();
  const shown = pane.getByRole("region", { name: "Selected message: Synthetic subject 0" });
  await expect(shown).toBeFocused();
  await expect(shown.frameLocator("iframe.body").getByText("Body of message 100")).toBeVisible();
  // The message shown before is back in the stack, in list order.
  const cards = pane.getByRole("list", { name: "Other selected messages" }).getByRole("button");
  await expect(cards.nth(0)).toHaveAccessibleName(/^Show Sender 1,/);
  await expect(cards.nth(1)).toHaveAccessibleName(/^Show Sender 2,/);
  await expect(page.getByText("3 selected")).toBeVisible();
});

test("five cards at most, then 'and n more'; only shown bodies are read and none is marked read", async ({ page }) => {
  await nineRows(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await expect(page.locator(".message-card").first()).toBeVisible();
  const before = (await loads(page)).length;
  const writesBefore = await writes(page);
  await rows.nth(7).click({ modifiers: ["Shift"] });
  const pane = page.locator(".summary");
  await expect(pane.getByRole("heading", { name: "8 messages selected" })).toBeVisible();
  await expect(pane.getByRole("region", { name: "Selected message: Synthetic subject 7" })).toBeVisible();
  await expect(pane.getByRole("list", { name: "Other selected messages" }).getByRole("button")).toHaveCount(5);
  await expect(pane.getByText("and 2 more")).toBeVisible();
  await expect(pane.locator("iframe.body")).toHaveCount(1);
  // One body for the shown message, not eight.
  expect((await loads(page)).slice(before)).toEqual([107]);
  await page.waitForTimeout(300);
  expect(await writes(page)).toBe(writesBefore);
  // The bulk actions are still there.
  const actions = pane.getByRole("group", { name: "Actions on the selected messages" });
  for (const name of ["Delete", "Archive", "Move to…", "Flag", "Clear selection"]) {
    await expect(actions.getByRole("button", { name, exact: true })).toBeVisible();
  }
  await actions.getByRole("button", { name: "Clear selection" }).click();
  await expect(pane).toHaveCount(0);
});

test("the selection pane works with the reading pane at the bottom", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("readingPane", "bottom"));
  await nineRows(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ["ControlOrMeta"] });
  const pane = page.locator(".summary");
  await expect(pane.getByRole("region", { name: "Selected message: Synthetic subject 1" })).toBeVisible();
  await expect(pane.getByRole("list", { name: "Other selected messages" }).getByRole("button")).toHaveCount(1);
});
