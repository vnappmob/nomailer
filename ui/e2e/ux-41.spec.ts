/**
 * Card ux-41, slice 1 (D51): the server settings in Settings (since card ux-65
 * the Server tab of Account details), prefilled from the stored settings; Test before Save, with no
 * "Save anyway"; the result of each server; a moved mailbox or another
 * server type saved after a confirmation (slices 3 to 5); and "Check server settings…" from the
 * sign-in banner and a network error. Against the stub bridge, whose
 * account 1 is an IMAP account. See "Changing an account's settings" in
 * docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, openDetails } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function openSheet(page: Page) {
  await page.goto("/?window=settings#accounts");
  const sheet = await openDetails(page, undefined, "Server");
  await expect(sheet.locator("[data-change-settings]")).toBeVisible();
  return sheet;
}

const host = (page: Page, which: "Incoming" | "Outgoing") =>
  page.getByRole("group", { name: new RegExp(`^${which}`) }).getByLabel("Host");

test("the form is prefilled, marks changes, and Save waits for a passed test of exactly those values", async ({ page }) => {
  const sheet = await openSheet(page);
  await expect(sheet.getByLabel("Server type")).toHaveValue("imap");
  await expect(host(page, "Incoming")).toHaveValue("imap.example.test");
  await expect(host(page, "Outgoing")).toHaveValue("smtp.example.test");
  await expect(sheet.getByLabel("Sending address")).toHaveValue("pilot@example.test");
  await expect(sheet.getByLabel("Password")).toHaveValue("");
  await expect(sheet.getByLabel("Password")).toHaveAttribute("placeholder", "Leave empty to keep the saved password");
  // Nothing changed: the footer has Done only.
  const save = sheet.getByRole("button", { name: "Save" });
  await expect(save).toHaveCount(0);
  // The server type offers JMAP and IMAP, never POP3 for an IMAP account.
  await expect(sheet.getByLabel("Server type").locator("option")).toHaveText(["JMAP", "IMAP and SMTP"]);

  await host(page, "Incoming").fill("mail.example.test");
  await expect(save).toBeDisabled();
  await expect(sheet).toContainText("Test the new settings before saving.");
  await expect(sheet.locator("[data-was=incoming]")).toHaveText("Was imap.example.test");
  // STARTTLS moves the usual port with it, and the whole server is named.
  await page.getByRole("group", { name: /^Outgoing/ }).getByLabel("Security").selectOption("starttls");
  await expect(page.getByRole("group", { name: /^Outgoing/ }).getByLabel("Port")).toHaveValue("587");
  await expect(sheet.locator("[data-was=outgoing]")).toHaveText("Was smtp.example.test:465 · SSL/TLS");

  await sheet.getByRole("button", { name: "Test" }).click();
  const result = sheet.locator("[data-test-result]");
  await expect(result).toHaveAttribute("data-test-result", "same");
  await expect(result).toContainText("Signed in to both servers");
  await expect(result).toContainText("Incoming (IMAP)");
  await expect(result).toContainText("mail.example.test:993 · SSL/TLS");
  await expect(result).toContainText("Outgoing (SMTP)");
  await expect(result).toContainText("smtp.example.test:587 · STARTTLS");
  await expect(result).toContainText("Same mailbox. nomailer reconnects; nothing is downloaded again.");
  await expect(save).toBeEnabled();

  // Any edit clears the result: Save needs a new test.
  await sheet.getByLabel("User name").fill("pilot");
  await expect(result).toHaveCount(0);
  await expect(save).toBeDisabled();
  await sheet.getByLabel("User name").fill("pilot@example.test");
  await expect(save).toBeDisabled();
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(save).toBeEnabled();
  await save.click();
  // The tab stays open and says so; the footer is back to Done.
  await expect(sheet.locator("[data-settings-note]")).toContainText("The server settings of Test account were saved.");
  await expect(sheet.getByRole("button", { name: "Done" })).toBeFocused();

  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved).toHaveLength(1);
  const [id, settings, password] = saved[0]!;
  expect(id).toBe(1);
  expect(password).toBeNull();
  expect(settings).toMatchObject({
    kind: "imap",
    username: "pilot@example.test",
    incoming: { host: "mail.example.test", port: 993, security: "tls" },
    outgoing: { host: "smtp.example.test", port: 587, security: "starttls" },
  });
});

test("a refused SMTP sign-in names the server, marks the password and keeps Save off", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      testAccountSettings: (_id: unknown, s: { incoming: { host: string; port: number; security: string }; outgoing: { host: string; port: number; security: string } }) => ({
        servers: [
          { role: "incoming", protocol: "IMAP", ...s.incoming, signedIn: true, kind: null, message: null },
          {
            role: "outgoing",
            protocol: "SMTP",
            ...s.outgoing,
            signedIn: false,
            kind: "auth",
            message: "The SMTP server refused the user name or password. Check them, or ask your provider whether the SMTP server needs a different user name.",
          },
        ],
        verdict: null,
        movedBecause: null,
        gained: [],
        lost: [],
        passed: false,
      }),
    };
  });
  const sheet = await openSheet(page);
  await host(page, "Incoming").fill("mail.example.test");
  await sheet.getByLabel("Password").fill("typed-secret");
  await sheet.getByLabel("Password").press("Enter");
  const result = sheet.locator("[data-test-result=failed]");
  await expect(result).toContainText("Couldn't sign in to the SMTP server");
  await expect(result).toContainText("The SMTP server refused the user name or password.");
  await expect(result).toContainText("Refused");
  await expect(result).toContainText("Signed in");
  await expect(sheet.getByLabel("Password")).toHaveAttribute("aria-invalid", "true");
  await expect(sheet.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(sheet).toContainText("Your account keeps its current settings.");
  // The typed password is what was tested.
  expect((await argsOf(page, "testAccountSettings"))[0]![2]).toBe("typed-secret");
  // Escape asks first; Discard changes leaves the sheet; nothing was saved.
  await page.keyboard.press("Escape");
  await sheet.locator("[data-unsaved-bar]").getByRole("button", { name: "Discard changes" }).click();
  await expect(sheet).toHaveCount(0);
  expect(await argsOf(page, "changeAccountSettings")).toHaveLength(0);
});

test("a TLS failure points at the security and port", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      testAccountSettings: () => ({
        servers: [
          {
            role: "incoming",
            protocol: "IMAP",
            host: "imap.example.test",
            port: 143,
            security: "starttls",
            signedIn: false,
            kind: "tls",
            message: "imap.example.test didn't accept a secure connection on port 143 with STARTTLS. Try SSL/TLS on port 993.",
          },
          { role: "outgoing", protocol: "SMTP", host: "smtp.example.test", port: 465, security: "tls", signedIn: true, kind: null, message: null },
        ],
        verdict: null,
        movedBecause: null,
        gained: [],
        lost: [],
        passed: false,
      }),
    };
  });
  const sheet = await openSheet(page);
  const incoming = page.getByRole("group", { name: /^Incoming/ });
  await incoming.getByLabel("Security").selectOption("starttls");
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(sheet.getByRole("alert")).toContainText("Couldn't sign in to the IMAP server");
  await expect(sheet.getByRole("alert")).toContainText("Not secured");
  await expect(incoming.getByLabel("Security")).toHaveAttribute("aria-invalid", "true");
  await expect(incoming.getByLabel("Port")).toHaveAttribute("aria-invalid", "true");
  await expect(incoming.getByLabel("Host")).toHaveAttribute("aria-invalid", "false");
});

test("a moved mailbox is saved only after the confirmation of what is kept", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      testAccountSettings: () => ({
        servers: [
          { role: "incoming", protocol: "IMAP", host: "imap.other.example.test", port: 993, security: "tls", signedIn: true, kind: null, message: null },
          { role: "outgoing", protocol: "SMTP", host: "smtp.other.example.test", port: 465, security: "tls", signedIn: true, kind: null, message: null },
        ],
        verdict: "moved",
        movedBecause: "fingerprint",
        gained: ["Calendars"],
        lost: [],
        passed: true,
        pending: { kept: ["Rules"], held: ["Flag 'Invoice 1182'"], notMade: ["Move 'Invoice 1182' to Vendors"], heldSends: 1, unconfirmedSends: 0 },
        localMail: null,
        storedBytes: 1048576,
        restartDownloads: false,
      }),
    };
  });
  const sheet = await openSheet(page);
  await host(page, "Incoming").fill("imap.other.example.test");
  await sheet.getByRole("button", { name: "Test" }).click();
  const result = sheet.locator("[data-test-result=moved]");
  await expect(result).toContainText("Signed in to both servers");
  await expect(result).toContainText("This is a different mailbox.");
  await expect(result).toContainText("downloads this account's mail again");
  await expect(result).toContainText("The new server also offers Calendars.");
  await sheet.getByRole("button", { name: "Save" }).click();
  const confirm = sheet.locator("[data-switch-confirm]");
  await expect(confirm).toContainText("Switch this account to the new server?");
  await expect(confirm.getByRole("region", { name: "Kept" })).toContainText("Rules");
  await expect(confirm.getByRole("region", { name: "Downloaded again from the new server" })).toContainText("1.0 MB stored now");
  await expect(confirm.getByRole("region", { name: "Downloaded again from the new server" })).toContainText("Flag 'Invoice 1182', once the message is on the new server");
  await expect(confirm.getByRole("region", { name: "Not made on the new server" })).toContainText("Move 'Invoice 1182' to Vendors");
  await expect(confirm).toContainText("One message waits on the old server to be sent later.");
  await expect(confirm).toContainText("Mail that is only on the old server is not copied.");
  // Back, in the sheet's footer, has the focus; Escape goes back to the form; nothing was saved.
  await expect(sheet.getByRole("button", { name: "Back" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  expect(await argsOf(page, "changeAccountSettings")).toHaveLength(0);
  await sheet.getByRole("button", { name: "Save" }).click();
  await sheet.getByRole("button", { name: "Switch and download" }).click();
  await expect(confirm).toHaveCount(0);
  await expect(sheet.locator("[data-settings-note]")).toContainText("now uses imap.other.example.test");
  const saved = await argsOf(page, "changeAccountSettings");
  expect(saved).toHaveLength(1);
  expect(saved[0]![3]).toEqual({ switchMailbox: true, downloadAll: false, uploadLocal: false });
});

test("a JMAP account shows the server address; another server type is announced", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      accountSettings: {
        settings: {
          kind: "jmap",
          server: "https://mail.example.test/jmap/session",
          username: "pilot@example.test",
          email: "",
          incoming: null,
          outgoing: null,
          leaveOnServer: false,
          leaveDays: 0,
        },
        kinds: ["jmap", "imap"],
      },
    };
  });
  const sheet = await openSheet(page);
  const server = sheet.getByLabel("Server address");
  await expect(server).toHaveValue("https://mail.example.test/jmap/session");
  await expect(sheet).toContainText("Only secure addresses that start with https:// are accepted.");
  await server.fill("https://jmap.example.test");
  await expect(sheet).toContainText("Was https://mail.example.test/jmap/session");
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(sheet.locator("[data-test-result=same]")).toContainText("Server (JMAP)");
  await expect(sheet.locator("[data-test-result=same]")).toContainText("jmap.example.test");
  // Another server type: the notice says what it would mean.
  await sheet.getByLabel("Server type").selectOption("imap");
  await expect(sheet.locator("[data-kind-change]")).toContainText("Changing from JMAP to IMAP downloads this account's mail again");
  await expect(host(page, "Incoming")).toHaveValue("");
  await sheet.getByRole("button", { name: "Test" }).click();
  await expect(sheet.getByRole("alert")).toHaveText("Enter the IMAP server's host name.");
});

test("Settings opened at server-1 shows the Server tab; the web client has the password only", async ({ page }) => {
  await page.goto("/?window=settings#server-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(sheet.getByRole("button", { name: "Check against published settings" })).toBeFocused();
  await expect(sheet.locator("[data-change-settings]")).toBeVisible();
  await page.addInitScript(() => {
    window.__nomailerStubProps = { "settings.hidden": ["account-settings"] };
  });
  await page.goto("/?window=settings#accounts");
  const web = await openDetails(page, undefined, "Server");
  await expect(web.locator("[data-change-settings]")).toHaveCount(0);
  await expect(web.getByRole("button", { name: "Check against published settings" })).toHaveCount(0);
  await expect(web.getByLabel("Password")).toBeVisible();
});

test("the sign-in banner and a network error offer Check server settings", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await expect.poll(async () => (await calls(page)).includes("onSyncError")).toBe(true);
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "auth", message: "The server refused the username or password." } }),
  );
  const banner = page.locator(".signin-banner");
  await banner.getByRole("button", { name: "Check server settings…" }).click();
  expect((await argsOf(page, "openSettings")).at(-1)).toEqual(["server-1"]);

  await page.evaluate(() =>
    window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "network", message: "Could not reach the server." } }),
  );
  await expect(banner).toHaveCount(0);
  await page.locator(".status").getByRole("button", { name: "Check server settings…" }).click();
  expect((await argsOf(page, "openSettings")).at(-1)).toEqual(["server-1"]);

  // Another kind of error does not offer it.
  await page.evaluate(() => window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "server", message: "Refused." } }));
  await expect(page.locator(".status").getByRole("button", { name: "Check server settings…" })).toHaveCount(0);
});
