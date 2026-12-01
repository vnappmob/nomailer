/**
 * Card ux-65: everything about an account happens in one Account details
 * sheet, and no second dialog is ever stacked on it (design reference
 * `settings-acct-sheet-*`). Rows have no "More actions" button; a click or
 * Enter opens the sheet. The Server tab holds the change form of card ux-41
 * with the password as a field; Test, Save, the comparison with the published
 * settings and the switch confirmation are states of that tab. Remove is a tab
 * with the confirmation inside. Leaving the Server tab with changes shows the
 * unsaved bar in the sheet's footer.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** Every open dialog of the page: the Account details sheet must be the only one. */
const dialogs = (page: Page) => page.locator("[role=dialog], [role=alertdialog]");

async function withAccounts(page: Page) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(() => {
    type A = { id: number; name: string; username: string; isDefault: boolean; colour: number; mail?: boolean; calendar?: boolean; contacts?: boolean; host?: string };
    const list: A[] = [
      { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
      { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, colour: 4 },
      { id: 50, name: "Public holidays", username: "", isDefault: false, colour: 5, mail: false, calendar: true, contacts: false, host: "calendars.example.test" },
    ];
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      removeAccount: (id: unknown) => {
        const at = list.findIndex((x) => x.id === id);
        if (at >= 0) list.splice(at, 1);
      },
      listOutbox: (id: unknown) => (id === 1 ? [{ id: 9 }] : []),
      offlineMail: {
        kind: "offline",
        windowMonths: 3,
        cacheMb: 2048,
        bodyBytes: 640 * 1024 * 1024,
        searchBytes: 85 * 1024 * 1024,
        stored: 12480,
        total: 18230,
        complete: false,
        state: "downloading",
        slow: false,
        cutAt: null,
        serverSearch: true,
      },
      accountQuota: { used: 6_900_000_000, limit: 9_300_000_000, percent: 74, level: "ok" },
    };
  });
}

const rows = (page: Page) => page.locator("[data-account-row]");
const row = (page: Page, name: string) => rows(page).filter({ hasText: name }).first();
const sheetOf = (page: Page) => page.getByRole("dialog", { name: "Account details" });
const host = (page: Page, which: "Incoming" | "Outgoing") => page.getByRole("group", { name: new RegExp(`^${which}`) }).getByLabel("Host");

async function open(page: Page, name: string, tab?: string) {
  await row(page, name).click();
  const sheet = sheetOf(page);
  await expect(sheet).toBeVisible();
  if (tab) await sheet.getByRole("tab", { name: tab }).click();
  return sheet;
}

test("ux-65: rows have no More actions; a click or Enter opens the one sheet", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  await expect(rows(page)).toHaveCount(4);
  await expect(page.getByRole("button", { name: /^More actions/ })).toHaveCount(0);
  await expect(page.locator("[data-account-menu]")).toHaveCount(0);
  // No context menu either: a right-click does nothing.
  await row(page, "Personal").click({ button: "right" });
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-list.png" });

  await row(page, "Personal").click();
  await expect(sheetOf(page)).toBeVisible();
  await expect(dialogs(page)).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(dialogs(page)).toHaveCount(0);
  await expect(page.locator("[data-open-details='2']")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(sheetOf(page)).toBeVisible();
  await expect(sheetOf(page).getByRole("heading", { name: "Personal" })).toBeVisible();
});

test("ux-65: the tabs of each kind of account; General holds name, colour, default and quota", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Work");
  await expect(sheet.getByRole("tab")).toHaveText(["General", "Server", "Remove"]);
  await expect(sheet.getByLabel("Account name", { exact: true })).toHaveValue("Work");
  await expect(sheet.getByRole("group", { name: "Colour of Work" }).getByRole("button")).toHaveCount(8);
  await expect(sheet).toContainText("New messages are sent from this account.");
  await expect(sheet.locator("[data-quota-account]")).toContainText("(74%)");
  await expect(sheet.locator(".as-foot").getByRole("button")).toHaveText(["Done"]);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-general.png" });

  // Offline mail is a group of General (card ux-70).
  await expect(sheet.getByLabel("Storage limit")).toHaveValue("2048");
  await sheet.getByRole("tab", { name: "Server" }).click();
  await expect(host(page, "Incoming")).toHaveValue("imap.example.test");
  await expect(sheet.getByLabel("Password")).toHaveAttribute("placeholder", "Leave empty to keep the saved password");
  await expect(sheet.getByRole("button", { name: "Check against published settings" })).toBeVisible();
  await sheet.getByRole("tab", { name: "Remove" }).click();
  await expect(sheet.getByRole("heading", { name: "Remove Work from this computer" })).toBeVisible();
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(dialogs(page)).toHaveCount(0);

  // Opened again in the same window, the sheet shows the tab last seen.
  await row(page, "Work").click();
  await expect(sheetOf(page).getByRole("tab", { name: "Remove" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Escape");

  const sub = await open(page, "Public holidays");
  await expect(sub.getByRole("tab")).toHaveText(["General", "Subscription", "Remove"]);
  await expect(sub.getByRole("button", { name: "Set as default" })).toHaveCount(0);
  await sub.getByRole("tab", { name: "Subscription" }).click();
  await expect(sub.getByRole("button", { name: "Refresh now" })).toBeVisible();
  await sub.getByRole("button", { name: "Change address…" }).click();
  await expect(dialogs(page)).toHaveCount(1);
});

test("ux-65: Test and Save happen in the Server tab; the result is pinned above the footer", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Personal", "Server");
  const foot = sheet.locator(".as-foot");
  await expect(foot.getByRole("button")).toHaveText(["Done"]);
  await host(page, "Incoming").fill("mail.example.test");
  await expect(sheet.locator("[data-was=incoming]")).toHaveText("Was imap.example.test");
  await expect(foot.getByRole("button")).toHaveText(["Discard changes", "Test", "Save"]);
  const save = foot.getByRole("button", { name: "Save" });
  await expect(save).toBeDisabled();
  await expect(foot).toContainText("Test the new settings before saving.");
  await foot.getByRole("button", { name: "Test" }).click();
  const result = sheet.locator("[data-test-result=same]");
  await expect(result).toContainText("Signed in to both servers");
  await expect(save).toBeEnabled();
  await expect(dialogs(page)).toHaveCount(1);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-server-test.png" });
  await save.click();
  await expect(sheet.locator("[data-settings-note]")).toContainText("The server settings of Personal were saved.");
  await expect(foot.getByRole("button")).toHaveText(["Done"]);
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved).toHaveLength(1);
  expect(saved[0]![0]).toBe(2);
  expect(saved[0]![1]).toMatchObject({ incoming: { host: "mail.example.test" } });
});

test("ux-65: Check against published settings is a state of the Server tab", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Personal", "Server");
  await sheet.getByRole("button", { name: "Check against published settings" }).click();
  await expect(sheet.locator("[data-repair-row=server]")).toHaveAttribute("data-differs", "true");
  await expect(sheet.locator("[data-repair-outcome=differs]")).toContainText("publishes different settings");
  await expect(sheet.getByRole("button", { name: "Server settings" })).toBeFocused();
  await expect(sheet.locator(".as-foot").getByRole("button")).toHaveText(["Check again", "Use these settings"]);
  await expect(dialogs(page)).toHaveCount(1);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-server-repair.png" });
  // Escape goes back to the form, not out of the sheet.
  await page.keyboard.press("Escape");
  await expect(host(page, "Incoming")).toHaveValue("imap.example.test");
  await expect(sheetOf(page)).toBeVisible();
  await sheet.getByRole("button", { name: "Check against published settings" }).click();
  await sheet.getByRole("button", { name: "Use these settings" }).click();
  await expect(host(page, "Incoming")).toHaveValue("mail.example.test");
  await expect(sheet.locator(".as-foot").getByRole("button", { name: "Save" })).toBeDisabled();
  expect(await argsOf(page, "testAccountSettings")).toEqual([]);
  expect(await argsOf(page, "changeAccountSettings")).toEqual([]);
});

test("ux-65: a moved mailbox is confirmed inside the tab with the other tabs off", async ({ page }) => {
  await withAccounts(page);
  await page.addInitScript(() => {
    const o = window.__nomailerStubOverrides as Record<string, unknown>;
    o.testAccountSettings = () => ({
      servers: [
        { role: "incoming", protocol: "IMAP", host: "imap.other.example.test", port: 993, security: "tls", signedIn: true, kind: null, message: null },
        { role: "outgoing", protocol: "SMTP", host: "smtp.other.example.test", port: 465, security: "tls", signedIn: true, kind: null, message: null },
      ],
      verdict: "moved",
      movedBecause: "fingerprint",
      gained: [],
      lost: [],
      passed: true,
      pending: { kept: ["Rules"], held: [], notMade: ["Move 'Invoice 1182' to Vendors"], heldSends: 0, unconfirmedSends: 0 },
      localMail: null,
      storedBytes: 1048576,
      restartDownloads: false,
    });
  });
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Personal", "Server");
  await host(page, "Incoming").fill("imap.other.example.test");
  const foot = sheet.locator(".as-foot");
  await foot.getByRole("button", { name: "Test" }).click();
  await foot.getByRole("button", { name: "Save" }).click();
  await expect(sheet.locator("[data-switch-confirm]")).toContainText("Not made on the new server");
  await expect(foot.getByRole("button", { name: "Back" })).toBeFocused();
  await expect(sheet.getByRole("tab", { name: "General" })).toBeDisabled();
  await expect(dialogs(page)).toHaveCount(1);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-server-moved.png" });
  await foot.getByRole("button", { name: "Switch and download" }).click();
  await expect(sheet.locator("[data-settings-note]")).toContainText("Personal now uses imap.other.example.test.");
  await expect(sheet.getByRole("tab", { name: "General" })).toBeEnabled();
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved[0]![3]).toEqual({ switchMailbox: true, downloadAll: false, uploadLocal: false });
});

test("ux-65: the unsaved bar asks in the footer; its Save works once Test has passed", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Personal", "Server");
  await host(page, "Incoming").fill("mail.example.test");
  // Another tab: the bar, and the Server tab stays.
  await sheet.getByRole("tab", { name: "General" }).click();
  const bar = sheet.locator("[data-unsaved-bar]");
  await expect(bar).toContainText("The server settings have changes that are not saved.");
  await expect(bar.getByRole("button", { name: "Keep editing" })).toBeFocused();
  await expect(bar.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(dialogs(page)).toHaveCount(1);
  await bar.getByRole("button", { name: "Keep editing" }).click();
  await expect(bar).toHaveCount(0);
  await sheet.locator(".as-foot").getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=same]")).toBeVisible();
  // Escape: the bar again, now with Save on.
  await page.keyboard.press("Escape");
  await expect(bar).toContainText("They passed the test.");
  await expect(bar.getByRole("button", { name: "Save" })).toBeEnabled();
  await expect(dialogs(page)).toHaveCount(1);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-unsaved.png" });
  await bar.getByRole("button", { name: "Save" }).click();
  await expect(dialogs(page)).toHaveCount(0);
  expect(await argsOf(page, "changeAccountSettings")).toHaveLength(1);

  // Discard changes goes on with what was asked: here, another tab.
  const again = await open(page, "Personal", "Server");
  await host(page, "Incoming").fill("other.example.test");
  await again.getByRole("tab", { name: "Remove" }).click();
  await again.locator("[data-unsaved-bar]").getByRole("button", { name: "Discard changes" }).click();
  await expect(again.getByRole("tab", { name: "Remove" })).toHaveAttribute("aria-selected", "true");
  await again.getByRole("tab", { name: "Server" }).click();
  await expect(host(page, "Incoming")).toHaveValue("imap.example.test");
  expect(await argsOf(page, "changeAccountSettings")).toHaveLength(1);
});

test("ux-65: a sign-in error opens the sheet on Server with the pinned error and the password first", async ({ page }) => {
  await withAccounts(page);
  await page.addInitScript(() => {
    const o = window.__nomailerStubOverrides as Record<string, unknown>;
    o.updatePassword = (_id: unknown, password: unknown) => {
      if (password !== "right") throw { kind: "auth", message: "Refused." };
    };
  });
  await page.goto("/?window=settings#password-2");
  const sheet = sheetOf(page);
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(sheet.locator("[data-signin-error]")).toContainText("Couldn't sign in to the IMAP server");
  const field = sheet.getByLabel("Password");
  await expect(field).toBeFocused();
  await expect(row(page, "Personal").locator("[data-status-line]")).toHaveText("Can't sign in");
  await expect(sheet.locator(".as-foot").getByRole("button", { name: "Test and save password" })).toBeDisabled();
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-signin-error.png" });
  await field.fill("wrong");
  const save = sheet.locator(".as-foot").getByRole("button", { name: "Test and save password" });
  await save.click();
  await expect(sheet.getByRole("alert").filter({ hasText: "did not accept this password" })).toBeVisible();
  await field.fill("right");
  await save.click();
  await expect(sheet.locator("[data-settings-note]")).toHaveText("Signed in. The password of Personal was saved.");
  await expect(sheet.locator("[data-signin-error]")).toHaveCount(0);
  await expect(row(page, "Personal").locator("[data-status-line]")).toHaveCount(0);
  expect(await argsOf(page, "updatePassword")).toEqual([
    [2, "wrong"],
    [2, "right"],
  ]);
  expect(await argsOf(page, "changeAccountSettings")).toEqual([]);
  // A row that cannot sign in opens on Server, too.
  await page.evaluate(() => window.__nomailerStub?.emit("onSyncError", { accountId: 4, error: { kind: "auth", message: "Refused." } }));
  await page.keyboard.press("Escape");
  await row(page, "Harbor Shop").click();
  await expect(sheetOf(page).getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
});

test("ux-65: Remove confirms inside its tab; the next account in the list becomes the default", async ({ page }) => {
  await withAccounts(page);
  await page.goto("/?window=settings&page=accounts");
  const sheet = await open(page, "Work", "Remove");
  await expect(sheet.getByRole("heading", { name: "Remove Work from this computer" })).toBeVisible();
  await expect(sheet.locator("[data-remove-outbox]")).toHaveText("One message in the Outbox, which will not be sent");
  await expect(sheet.locator("[data-next-default='2']")).toHaveText("Work is your default account. The next account in the list, Personal, becomes the default.");
  await expect(sheet.locator(".as-foot")).toContainText("Nothing is removed until you press Remove Work.");
  await expect(dialogs(page)).toHaveCount(1);
  await page.screenshot({ animations: "disabled", path: "test-results/ux-65-remove.png" });
  expect(await argsOf(page, "removeAccount")).toEqual([]);
  await sheet.getByRole("button", { name: "Remove Work" }).click();
  await expect.poll(() => argsOf(page, "removeAccount")).toEqual([[1]]);
  await expect(dialogs(page)).toHaveCount(0);
  await expect(rows(page)).toHaveCount(3);
  await expect(page.locator("[data-open-details='2']")).toBeFocused();

  // An account that is not the default says nothing about it.
  const shop = await open(page, "Harbor Shop", "Remove");
  await expect(shop.locator("[data-next-default]")).toHaveCount(0);
});
