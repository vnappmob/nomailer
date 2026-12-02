/**
 * Card p5-12: servers whose provider expects an app password, checked in
 * WebKit against the stub bridge (design reference
 * `settings-add-account-app-password`, `-app-password-refused` and
 * `settings-acct-sheet-signin-error-app-password`). The shell reports a
 * sign-in profile with the servers; the UI only reads its fields. A refused
 * sign-in may carry the server's own words ("Server says"), whose `https:`
 * addresses open in the browser through the bridge. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const PROFILE = {
  providerName: "Google",
  serviceName: "Gmail",
  accountName: "Google Account",
  requirement: "2-Step Verification",
  passwordKind: "app_password",
  helpUrl: "https://support.google.com/accounts/answer/185833",
};
const SAYS = "Application-specific password required: https://help.example.test/apw (Failure)";
const SESSION =
  "imaps://imap.gmail.com:993/?smtp=submission://smtp.gmail.com:587&address=yourname%40example.test";

/** Opens the found step; `addAccount` refuses every password but "abcd efgh ijkl mnop". */
async function found(page: Page, profile: typeof PROFILE | null) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([profile, session, says]) => {
      window.__nomailerStubOverrides = {
        discoverServer: () => ({
          sessionUrl: session,
          host: "imap.gmail.com",
          via: "DNS SRV records of your email domain (IMAP and SMTP)",
          protocol: "imap",
          servers: [
            { role: "imap", host: "imap.gmail.com", port: 993, security: "tls" },
            { role: "smtp", host: "smtp.gmail.com", port: 587, security: "starttls" },
          ],
          signInProfile: profile,
        }),
        addAccount: (_server: unknown, _user: unknown, password: unknown) => {
          if (password !== "abcd efgh ijkl mnop") {
            throw { kind: "auth", message: "IMAP server: refused", server: "incoming", serverSays: says };
          }
          return { id: 7, name: "yourname@example.test", username: "yourname@example.test", isDefault: false };
        },
      };
    },
    [profile, SESSION, SAYS] as const,
  );
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByLabel("Email address").fill("yourname@example.test");
  await page.getByLabel("Password").fill("account password");
  await page.getByRole("button", { name: "Continue" }).click();
}

test("p5-12: the found step asks for an app password with the provider's link", async ({ page }) => {
  await found(page, PROFILE);
  const sheet = page.getByRole("dialog", { name: "Connect to your server" });
  await expect(sheet.getByText("We found Google (imap.gmail.com)")).toBeVisible();
  const field = sheet.getByLabel("App password");
  await expect(field).toHaveValue("account password");
  await expect(sheet.getByText("Paste the code Google shows you.")).toBeVisible();
  const tip = sheet.locator("[data-app-password-tip]");
  await expect(tip).toContainText("Google needs an app password");
  await expect(tip).toContainText("Your Google Account password won't work here. Creating an app password needs 2-Step Verification.");
  await expect(sheet.getByRole("button", { name: "Connect", exact: true })).toBeFocused();
  await page.screenshot({ animations: "disabled", path: "test-results/p5-12-app-password.png" });
  await tip.getByRole("link", { name: "How to create an app password" }).click();
  expect(await argsOf(page, "openLink")).toEqual([[PROFILE.helpUrl]]);
  // The page itself never navigated away.
  await expect(sheet).toBeVisible();
});

test("p5-12: a refused password stays on the sheet with the pinned block and the server's words", async ({ page }) => {
  await found(page, PROFILE);
  const sheet = page.getByRole("dialog", { name: "Connect to your server" });
  await sheet.getByRole("button", { name: "Connect", exact: true }).click();
  const block = sheet.locator("[data-signin-error]");
  await expect(block).toContainText("Google didn't accept this password");
  await expect(block).toContainText(
    "Gmail needs an app password here, not your Google Account password. Create one, paste it above, then Connect again.",
  );
  await expect(block).toContainText(/Incoming \(IMAP\)\s*imap\.gmail\.com:993 · SSL\/TLS\s*Refused/);
  await expect(block).toContainText(/Outgoing \(SMTP\)\s*smtp\.gmail\.com:587 · STARTTLS\s*Not tried/);
  await expect(block.locator("[data-server-says]")).toHaveText(`Server says: ${SAYS}`);
  const field = sheet.getByLabel("App password");
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(sheet.locator("[data-app-password-tip]")).toHaveCount(0);
  await expect(sheet.getByText("Paste the code Google shows you.")).toHaveCount(0);
  await page.screenshot({ animations: "disabled", path: "test-results/p5-12-app-password-refused.png" });
  // Only the https address of the server's text is a link; it opens through the bridge.
  await block.locator("[data-server-says]").getByRole("link", { name: "https://help.example.test/apw" }).click();
  await block.locator("[data-help-link]").click();
  expect(await argsOf(page, "openLink")).toEqual([["https://help.example.test/apw"], [PROFILE.helpUrl]]);
  // Typing clears the outline; the block stays until the next Connect.
  await field.fill("abcd efgh ijkl mnop");
  await expect(field).toHaveAttribute("aria-invalid", "false");
  await expect(block).toBeVisible();
  await sheet.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(sheet).toHaveCount(0);
  // The UI sends what was pasted; the shell removes the spaces of an app password.
  expect((await argsOf(page, "addAccount")).map((a) => a[2])).toEqual(["account password", "abcd efgh ijkl mnop"]);
});

test("p5-12: without a profile a refusal goes back with the server's words under the error", async ({ page }) => {
  await found(page, null);
  const sheet = page.getByRole("dialog", { name: "Connect to your server" });
  await expect(sheet.getByText("We found imap.gmail.com")).toBeVisible();
  await expect(sheet.getByLabel("App password")).toHaveCount(0);
  await sheet.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("IMAP server: refused");
  await expect(page.locator("[data-server-says]")).toHaveText(`Server says: ${SAYS}`);
});

test("p5-12: a refused saved app password in Account details", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([profile, says]) => {
      window.__nomailerStubOverrides = {
        listAccounts: () => [
          { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1 },
          { id: 2, name: "Gmail", username: "yourname@example.test", isDefault: false, colour: 2, signInProfile: profile },
        ],
        updatePassword: () => {
          throw { kind: "auth", message: "IMAP server: refused", server: "incoming", serverSays: says };
        },
      };
    },
    [PROFILE, SAYS] as const,
  );
  await page.goto("/?window=settings#password-2");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  const field = sheet.getByLabel("App password");
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("placeholder", "New app password");
  await expect(sheet.getByText("Kept in the system keychain. Google needs an app password, not your account password.")).toBeVisible();
  const block = sheet.locator("[data-signin-error]");
  await expect(block).toContainText("Google refused the saved app password");
  await expect(block).toContainText("Create a new one, paste it above, then Test and save password.");
  await expect(block.locator("[data-server-says]")).toHaveCount(0);
  await expect(sheet.locator(".as-foot")).toContainText("Paste a new app password to sign in again.");
  await page.screenshot({ animations: "disabled", path: "test-results/p5-12-signin-error-app-password.png" });
  await block.locator("[data-help-link]").click();
  expect(await argsOf(page, "openLink")).toEqual([[PROFILE.helpUrl]]);
  await field.fill("wxyz wxyz wxyz wxyz");
  await sheet.locator(".as-foot").getByRole("button", { name: "Test and save password" }).click();
  await expect(block.locator("[data-server-says]")).toHaveText(`Server says: ${SAYS}`);
  await expect(block).toContainText("Google refused the saved app password");
});
