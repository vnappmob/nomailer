/**
 * Card ux-05: typed errors, background sync errors, updating a stored
 * password and retrying a refused change, checked in WebKit against the stub
 * bridge. See "Sign-in errors, stored passwords and refused changes" in
 * docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, openDetails } from "./helpers";

const AUTH = "The server refused the username or password. Check them and try again.";

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

function argsOf(page: Page, method: string): Promise<unknown[][]> {
  return page.evaluate(
    (m) => (window.__nomailerStub?.calls ?? []).filter((c) => c.method === m).map((c) => c.args),
    method,
  );
}

test("U2: the banner follows the error kind, not its wording", async ({ page }) => {
  await page.addInitScript((text) => {
    window.__nomailerStubOverrides = {
      // Auth wording with another kind: no banner.
      syncAccount: () => {
        throw { kind: "other", message: text };
      },
      // A queued change refused for the credentials, in other words: the banner.
      listOutbox: [{ draftId: 5, subject: "Budget", to: [], sending: true, failed: false, attempts: 2, error: "Sign-in failed.", errorKind: "auth" }],
    };
  }, AUTH);
  await openInbox(page);
  await expect(page.locator(".signin-banner")).toBeVisible();
});

test("U4: a background sync error shows the banner and a later success clears it", async ({ page }) => {
  await openInbox(page);
  await expect.poll(async () => (await calls(page)).includes("onSyncError")).toBe(true);
  const banner = page.locator(".signin-banner");
  await expect(banner).toHaveCount(0);
  await page.evaluate((text) => window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "auth", message: text } }), AUTH);
  await expect(banner).toBeVisible();
  await expect(page.locator(".status")).toContainText("The server refused the username or password");
  // Another account's error is not this one's.
  await page.evaluate(() => window.__nomailerStub?.emit("onSyncError", { accountId: 2, error: null }));
  await expect(banner).toBeVisible();
  await page.evaluate(() => window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: null }));
  await expect(banner).toHaveCount(0);
});

test("U1: Settings opened from the banner shows the account's password field; a refused password changes nothing", async ({ page }) => {
  await page.addInitScript((text) => {
    window.__nomailerStubOverrides = {
      updatePassword: (_id: number, password: string) => {
        if (password !== "right") throw { kind: "auth", message: text };
      },
    };
  }, AUTH);
  await page.goto("/?window=settings#password-1");
  // Since card ux-65 the password is a field of the Server tab of Account details.
  const sheet = page.getByRole("dialog", { name: "Account details" });
  const field = sheet.getByLabel("Password");
  await expect(field).toBeVisible();
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("type", "password");
  const save = sheet.getByRole("button", { name: "Test and save password" });
  await expect(save).toBeDisabled();
  await field.fill("wrong");
  await save.click();
  await expect(sheet.getByRole("alert").filter({ hasText: "The server did not accept this password." })).toBeVisible();
  await expect(field).toBeVisible();
  // The right one empties the field and says so.
  await field.fill("right");
  await field.press("Enter");
  await expect(field).toHaveValue("");
  await expect(sheet.getByRole("status").filter({ hasText: "Password saved." })).toBeVisible();
  await expect(field).toBeFocused();
  expect(await argsOf(page, "updatePassword")).toEqual([
    [1, "wrong"],
    [1, "right"],
  ]);
});

test("U1: the password field is in the Server tab and a typed password can be discarded", async ({ page }) => {
  await page.goto("/?window=settings");
  const sheet = await openDetails(page, undefined, "Server");
  const field = sheet.getByLabel("Password");
  await field.fill("typed");
  await field.press("Escape");
  await sheet.locator("[data-unsaved-bar]").getByRole("button", { name: "Discard changes" }).click();
  await expect(sheet).toHaveCount(0);
  await expect(page.locator("[data-open-details='1']")).toBeFocused();
  expect(await argsOf(page, "updatePassword")).toEqual([]);
});

test("U1: after a new password the main window syncs again and the banner goes", async ({ page }) => {
  await page.addInitScript((text) => {
    let refused = true;
    window.__nomailerStubOverrides = {
      syncAccount: () => {
        if (refused) {
          refused = false;
          throw { kind: "auth", message: text };
        }
        return { full: false, stored: 0, removed: 0 };
      },
    };
  }, AUTH);
  await openInbox(page);
  const banner = page.locator(".signin-banner");
  await expect(banner).toBeVisible();
  // Settings reports the change, as after updatePassword.
  await page.evaluate(() => window.__nomailerStub?.emit("onSettingsChanged", "accounts"));
  await expect(banner).toHaveCount(0);
  expect((await calls(page)).filter((c) => c === "syncAccount").length).toBe(2);
});

test("U3: Retry makes a refused change again through the queue", async ({ page }) => {
  await page.addInitScript(() => {
    let refused = [{ operationId: 11, action: "Move", subject: "Contract draft v3", error: "The server refused the change.", errorKind: "server" }];
    window.__nomailerStubOverrides = {
      listFailedChanges: () => refused,
      retryChange: () => {
        refused = [];
      },
    };
  });
  await openInbox(page);
  const notice = page.locator("#unsaved-changes");
  await notice.getByRole("button", { name: "Retry" }).click();
  await expect(notice).toHaveCount(0);
  expect(await argsOf(page, "retryChange")).toEqual([[1, 11]]);
});

test("U3: a change that cannot be made again stays, with the reason", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listFailedChanges: [{ operationId: 11, action: "Move", subject: "Contract draft v3", error: "refused", errorKind: "server" }],
      retryChange: () => {
        throw new Error("The destination folder no longer exists.");
      },
    };
  });
  await openInbox(page);
  const notice = page.locator("#unsaved-changes");
  await notice.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("The destination folder no longer exists.")).toBeVisible();
  await expect(notice).toContainText("Contract draft v3");
});
