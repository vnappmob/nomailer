/**
 * Card ux-41, slices 3 to 5 (D51): switching a POP3 account to another
 * server type keeps its mail as "On this computer" with the choice to
 * upload it; a POP3 account moved to another POP3 server chooses what to
 * download; "On this computer" in the folder pane with Upload to server…
 * and the notice of duplicates; and the account's card in Settings. Against
 * the stub bridge. See "Changing an account's settings" in
 * docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const pop3Form = {
  settings: {
    kind: "pop3",
    server: "",
    username: "pilot@example.test",
    email: "pilot@example.test",
    incoming: { host: "pop.example.test", port: 995, security: "tls" },
    outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
    leaveOnServer: false,
    leaveDays: 0,
  },
  kinds: ["jmap", "imap", "pop3"],
};

const signedIn = { signedIn: true, kind: null, message: null };

test("a POP3 account switched to JMAP keeps its mail on this computer, and may upload it", async ({ page }) => {
  await page.addInitScript(
    ([form, ok]) => {
      window.__nomailerStubOverrides = {
        accountSettings: form,
        testAccountSettings: () => ({
          servers: [{ role: "server", protocol: "JMAP", host: "mail.example.test", port: 443, security: "https", ...ok }],
          verdict: "moved",
          movedBecause: "protocol",
          gained: ["Calendars", "Contacts"],
          lost: [],
          passed: true,
          pending: { kept: [], held: [], notMade: [], heldSends: 0, unconfirmedSends: 0 },
          localMail: { count: 4212, bytes: 1395864371, fromDownloads: true },
          storedBytes: 0,
          restartDownloads: false,
        }),
      };
    },
    [pop3Form, signedIn] as const,
  );
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Server");
  await page.getByRole("button", { name: "Change settings…" }).click();
  const sheet = page.getByRole("dialog", { name: "Server settings" });
  await sheet.getByLabel("Server type").selectOption("jmap");
  await expect(sheet.locator("[data-kind-change]")).toContainText("the mail on this computer stays");
  await sheet.getByLabel("Server address").fill("https://mail.example.test");
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=moved]")).toContainText("Changing from POP3 to JMAP.");
  await sheet.getByRole("button", { name: "Save" }).click();
  const confirm = sheet.locator("[data-switch-confirm]");
  await expect(confirm.getByRole("region", { name: "Kept" })).toContainText(
    'The 4,212 messages on this computer, as folders under "On this computer"',
  );
  const group = confirm.getByRole("group", { name: "Mail on this computer" });
  await expect(group.getByLabel('Keep it apart, in "On this computer"')).toBeChecked();
  await group.getByLabel("Upload it to the server once the account has synced").check();
  await confirm.getByRole("button", { name: "Switch and download" }).click();
  await expect(sheet).toHaveCount(0);
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved[0]![3]).toEqual({ switchMailbox: true, downloadAll: false, uploadLocal: true });
});

test("a POP3 account on another POP3 server chooses between new mail and everything", async ({ page }) => {
  await page.addInitScript(
    ([form, ok]) => {
      window.__nomailerStubOverrides = {
        accountSettings: form,
        testAccountSettings: () => ({
          servers: [
            { role: "incoming", protocol: "POP3", host: "pop.new.example.test", port: 995, security: "tls", ...ok },
            { role: "outgoing", protocol: "SMTP", host: "smtp.example.test", port: 465, security: "tls", ...ok },
          ],
          verdict: "moved",
          movedBecause: "missing",
          gained: [],
          lost: [],
          passed: true,
          pending: null,
          localMail: null,
          storedBytes: 0,
          restartDownloads: true,
        }),
      };
    },
    [pop3Form, signedIn] as const,
  );
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Server");
  await page.getByRole("button", { name: "Change settings…" }).click();
  const sheet = page.getByRole("dialog", { name: "Server settings" });
  await page.getByRole("group", { name: /^Incoming/ }).getByLabel("Host").fill("pop.new.example.test");
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=moved]")).toContainText("This is a different POP3 mailbox.");
  await sheet.getByRole("button", { name: "Save" }).click();
  const confirm = sheet.locator("[data-switch-confirm]");
  await expect(confirm.getByLabel("Download only new mail")).toBeChecked();
  await confirm.getByLabel("Download everything on the server again").check();
  await confirm.getByRole("button", { name: "Switch", exact: true }).click();
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved[0]![3]).toEqual({ switchMailbox: true, downloadAll: true, uploadLocal: false });
});

const withLocal = [
  { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
  { id: 6, name: "Projects", role: null, parentId: null, total: 0, unread: 0, listComplete: true },
  { id: 20, name: "On this computer", role: null, parentId: null, total: 0, unread: 0, listComplete: true, local: true },
  { id: 21, name: "Inbox", role: null, parentId: 20, total: 2, unread: 0, listComplete: true, local: true },
  { id: 22, name: "Sent", role: null, parentId: 20, total: 1, unread: 0, listComplete: true, local: true },
];

test("On this computer is the last group, uploads a folder, and offers to remove duplicates", async ({ page }) => {
  await page.addInitScript((boxes) => {
    window.__nomailerStubOverrides = {
      listMailboxes: boxes,
      localMailStatus: { count: 3, bytes: 3000, duplicates: 2, heldWaiting: 0, heldDropped: 0, uploadPending: false },
      removeLocalDuplicates: 2,
    };
  }, withLocal);
  await page.goto("/");
  const root = page.locator("[data-folder='20']");
  await expect(root.locator("[data-on-computer]")).toBeVisible();
  await expect(root).toContainText("3");
  // The last folder of the account's list.
  const ids = await page.locator(".account-folders [data-folder]").evaluateAll((els) => els.map((e) => e.getAttribute("data-folder")));
  expect(ids.slice(-3)).toEqual(["20", "21", "22"]);

  await page.locator("[data-folder='21']").click();
  const notice = page.locator("[data-local-duplicates]");
  await expect(notice).toContainText("2 messages are on this computer and also on the server.");
  await notice.getByRole("button", { name: "Remove local copies…" }).click();
  const ask = page.getByRole("alertdialog", { name: "Remove local copies?" });
  await expect(ask).toContainText("2 messages on this computer are also on the server");
  await ask.getByRole("button", { name: "Remove local copies" }).click();
  await expect(page.getByText("2 local copies removed.")).toBeVisible();
  expect(await argsOf(page, "removeLocalDuplicates")).toEqual([[1]]);

  await page.locator("[data-folder='21']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Upload to server…" }).click();
  const dialog = page.getByRole("dialog", { name: "Upload to server" });
  await expect(dialog).toContainText("The 2 messages in “Inbox” go to the server folder you choose");
  // Server folders only; the Inbox is chosen first.
  await expect(dialog.getByLabel("Server folder")).toHaveValue("1");
  await expect(dialog.getByLabel("Server folder").locator("option")).toHaveText(["Inbox", "Projects"]);
  await dialog.getByLabel("Server folder").selectOption("6");
  await dialog.getByLabel("Keep a copy on this computer").check();
  await dialog.getByRole("button", { name: "Upload" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await argsOf(page, "uploadLocalFolder")).toEqual([[1, 21, 6, true]]);
});

test("the account card names the mail on this computer and changes that were not made", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      localMailStatus: { count: 4212, bytes: 1395864371, duplicates: 0, heldWaiting: 1, heldDropped: 2, uploadPending: false },
    };
  });
  await page.goto("/?window=settings#accounts");
  await openDetails(page);
  await expect(page.locator("[data-local-mail='1']")).toHaveText("On this computer: 4,212 messages, 1.3 GB. Only on this Mac.");
  await expect(page.locator("[data-held-waiting='1']")).toContainText("One change waits for its message");
  const dropped = page.locator("[data-held-dropped='1']");
  await expect(dropped).toContainText("2 changes were not made: the messages are not on the new server.");
  await dropped.getByRole("button", { name: "Dismiss" }).click();
  expect(await argsOf(page, "dismissDroppedChanges")).toEqual([[1]]);
});
