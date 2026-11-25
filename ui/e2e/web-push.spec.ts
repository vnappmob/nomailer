/**
 * Push in the web client (card p4-11), the UI's side: a sync that push
 * started is announced with `onMailChanged` and a refused stream with
 * `onSyncError`, and the UI reads the store again or shows the sign-in
 * banner without a sync of its own. The stub bridge stands in for the stream:
 * the test changes what the store returns and emits the events the web
 * bridge emits. The stream reader and the push loop are covered by Rust tests
 * in `crates/wasm/src/push.rs`, the bridge's glue by `ui/tests/webPush.test.mjs`.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

const row = (id: number, subject: string, minutesAgo: number) => ({
  id,
  subject,
  from: [{ name: "Avery Example", email: "avery@example.test" }],
  receivedAt: Date.now() - minutesAgo * 60_000,
  unread: true,
  flagged: false,
  preview: "Synthetic message.",
});

/** The web bridge's properties, an OAuth account, and an Inbox whose contents the test controls. */
async function asWebWithStream(page: Page) {
  await page.addInitScript(
    ({ first, pushed }) => {
      const w = window as unknown as { __pushed: boolean; __nomailerStubOverrides: unknown; __nomailerStubProps: unknown };
      w.__pushed = false;
      const rows = () => (w.__pushed ? [pushed, first] : [first]);
      const folder = (mailboxId: unknown, offset: unknown) => (mailboxId === 1 && offset === 0 ? rows() : []);
      w.__nomailerStubOverrides = {
        listAccounts: [
          { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true, signIn: "server" },
        ],
        listEmails: folder,
        listConversations: (m: unknown, o: unknown) =>
          folder(m, o).map((r) => ({ ...r, count: 1, unreadCount: r.unread ? 1 : 0 })),
      };
      w.__nomailerStubProps = {
        hasComposerWindow: false,
        "calendar.reminders.inPage": true,
        "settings.window": false,
      };
    },
    { first: row(21, "Earlier synthetic message", 90), pushed: row(22, "Pushed synthetic message", 1) },
  );
  await page.goto("/");
  await expect(page.getByText("Earlier synthetic message")).toBeVisible();
  await expect.poll(async () => (await calls(page)).includes("onMailChanged")).toBe(true);
  await expect.poll(async () => (await calls(page)).includes("onSyncError")).toBe(true);
}

const syncs = async (page: Page) => (await calls(page)).filter((m) => m === "syncAccount").length;

test("a change the stream announced appears without a sync of the UI's own", async ({ page }) => {
  await asWebWithStream(page);
  const before = await syncs(page);
  await page.evaluate(() => {
    (window as unknown as { __pushed: boolean }).__pushed = true;
    window.__nomailerStub?.emit("onMailChanged", 1);
  });
  await expect(page.getByText("Pushed synthetic message")).toBeVisible();
  expect(await syncs(page)).toBe(before);
  // Another account's change leaves this list alone.
  await page.evaluate(() => window.__nomailerStub?.emit("onMailChanged", 2));
  await expect(page.getByText("Pushed synthetic message")).toBeVisible();
});

test("a refused stream shows the sign-in banner, and the next good sync clears it", async ({ page }) => {
  await asWebWithStream(page);
  const banner = page.locator(".signin-banner");
  await expect(banner).toHaveCount(0);
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onSyncError", {
      accountId: 1,
      error: { kind: "auth", message: "The server refused the username or password. Check them and try again." },
    }),
  );
  await expect(banner).toBeVisible();
  // An OAuth account signs in again rather than typing a password.
  await expect(banner.getByRole("button", { name: /sign in again/i })).toBeVisible();
  // A lost connection is not a refused sign-in.
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "network", message: "The server could not be reached." } }),
  );
  await expect(banner).toHaveCount(0);
  await page.evaluate(() => window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: null }));
  await expect(banner).toHaveCount(0);
});
