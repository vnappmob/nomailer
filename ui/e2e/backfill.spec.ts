/**
 * The progress row of the background download of message lists (card
 * ux-33, D49), against the stub bridge: it replaces Load older for an
 * account whose folders are filled in the background, the list goes on as
 * pages arrive, and the row goes when the folder is complete.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

/** An Inbox of 8,315 messages of which `window.__stored` are in the store. */
async function downloadingInbox(page: Page, backfill: boolean, web = false) {
  await page.addInitScript(([withBackfill, onWeb]) => {
    const w = window as unknown as { __stored: number };
    w.__stored = 3;
    const now = Math.floor(Date.now() / 1000);
    const rows = (box: unknown, offset: unknown, limit: unknown) => {
      if (Number(box) !== 1) return [];
      const list = [];
      for (let i = Number(offset); i < Math.min(w.__stored, Number(offset) + Number(limit)); i++) {
        list.push({
          id: 1000 + i,
          subject: `Synthetic subject ${i}`,
          from: [{ name: `Sender ${i}`, email: `sender${i}@example.test` }],
          receivedAt: now - i * 3600,
          unread: false,
          flagged: false,
          preview: `Preview ${i}.`,
          count: 1,
          unreadCount: 0,
        });
      }
      return list;
    };
    const box = (id: number, name: string, role: string | null, total: number) => ({
      id,
      name,
      role,
      parentId: null,
      total,
      unread: 0,
      listComplete: false,
      backfill: withBackfill ? { stored: id === 1 ? w.__stored : 0, done: id !== 1 } : null,
    });
    window.__nomailerStubOverrides = {
      listMailboxes: () => [box(1, "Inbox", "inbox", 8315), box(2, "Sent", "sent", 0)],
      listEmails: rows,
      listConversations: rows,
      loadOlder: onWeb
        ? async () => {
            // One page of the open folder, listed when asked for: the row
            // shows while it is on its way.
            await new Promise((r) => setTimeout(r, 600));
            w.__stored = 5;
            return { stored: 2, complete: false };
          }
        : { stored: 0, complete: false },
    };
    if (onWeb) window.__nomailerStubProps = { backfillOnScroll: true };
  }, [backfill, web] as const);
}

const coverage = (stored: number, done: boolean) => ({ accountId: 1, mailboxId: 1, stored, total: 8315, done });

test("the end of a folder being downloaded shows its progress, not Load older", async ({ page }) => {
  await downloadingInbox(page, true);
  await page.goto("/");
  const row = page.locator("[data-backfill]");
  const text = row.locator("span.text");
  await expect(text).toHaveText("Downloading older messages… 3 of 8,315");
  await expect(row).toHaveAttribute("data-backfill", "running");
  await expect(row.getByRole("status")).toBeAttached();
  await expect(page.locator("button.row")).toHaveCount(3);
  // The open folder goes first in the background.
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window.__nomailerStub?.calls ?? [])
          .filter((c) => c.method === "focusMailbox")
          .map((c) => c.args[0]),
      ),
    )
    .toContain(1);
  // Reaching the end of the folder says so, so its download goes on even
  // while the background is paused (card ux-35).
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window.__nomailerStub?.calls ?? []).some(
          (c) => c.method === "focusMailbox" && c.args[0] === 1 && c.args[1] === true,
        ),
      ),
    )
    .toBe(true);

  // Two more messages reach the store: the list goes on, the count moves.
  await page.evaluate((e) => {
    (window as unknown as { __stored: number }).__stored = 5;
    window.__nomailerStub?.emit("onMailCoverage", e);
  }, coverage(5, false));
  await expect(page.locator("button.row")).toHaveCount(5);
  await expect(text).toHaveText("Downloading older messages… 5 of 8,315");
  // The live region still holds the first count: at most once a minute.
  await expect(row.getByRole("status")).toHaveText("Downloading older messages… 3 of 8,315");

  // Offline, the row says when it goes on.
  await page.context().setOffline(true);
  await expect(text).toHaveText("Older messages download when you're back online.");
  await expect(row).toHaveAttribute("data-backfill", "offline");
  await page.context().setOffline(false);

  // Complete: the row goes, and the server was never asked for older pages.
  await page.evaluate((e) => window.__nomailerStub?.emit("onMailCoverage", e), coverage(5, true));
  await expect(row).toHaveCount(0);
  expect(await calls(page)).not.toContain("loadOlder");
});

test("an account without the background download still loads older messages", async ({ page }) => {
  await downloadingInbox(page, false);
  await page.goto("/");
  await expect(page.locator("button.row")).toHaveCount(3);
  await expect.poll(() => calls(page)).toContain("loadOlder");
  await expect(page.locator("[data-backfill]")).toHaveCount(0);
});

test("the web client lists the open folder as the list is scrolled, with no background download", async ({ page }) => {
  await downloadingInbox(page, true, true);
  await page.goto("/");
  const row = page.locator("[data-backfill]");
  // The end of the stored rows asks for the next page; the row shows while it comes.
  await expect(row).toBeVisible();
  await expect(row.locator("span.text")).toHaveText("Downloading older messages… 3 of 8,315");
  await expect(page.locator("button.row")).toHaveCount(5);
  await expect(row).toHaveCount(0);
  const methods = await calls(page);
  expect(methods).toContain("loadOlder");
  // Nothing is asked to download in the background.
  expect(methods.filter((m) => m === "focusMailbox").length).toBe(0);
});
