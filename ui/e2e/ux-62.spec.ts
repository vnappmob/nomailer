/**
 * Card ux-62 (D84): adding a mailbox whose sign-in profile is OAuth, and
 * signing such an account in again, checked in WebKit against the stub
 * bridge (design reference `settings-add-account-microsoft*`,
 * `settings-acct-sheet-*-microsoft*`, `mail-error-microsoft`,
 * `onb-account-microsoft`). The provider's page never opens here: the stub
 * answers `startOAuthSignIn`, `waitOAuthSignIn` and `finishOAuthSignIn`, and
 * a held answer keeps the sheet in its waiting state. All data is synthetic.
 */
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };
const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );
const shot = (page: Page, name: string) => page.screenshot({ animations: "disabled", path: `test-results/ux-62-${name}.png` });

const ADDR = "minh.tran@contoso.example.test";
const OTHER = "minh.personal@outlook.example.test";
const PROFILE = {
  providerName: "Microsoft",
  serviceName: "Microsoft 365 or Outlook.com",
  accountName: "work or school account",
  requirement: "",
  method: "oauth",
  helpUrl: "https://outlook.example.test/mail/",
};
const SESSION = "imaps://outlook.office365.example.test:993/?smtp=submission://smtp.office365.example.test:587";
const CONSENT = "https://login.example.test/organizations/v2.0/adminconsent?client_id=00000000-0000-0000-0000-000000000000";

/**
 * The stub's answers for the OAuth steps. `wait` and `finish` are the
 * answers of `waitOAuthSignIn` and `finishOAuthSignIn`, or "hold" to keep
 * them back (a waiting state). `finish2` answers the second finish.
 */
type Plan = { wait?: unknown; finish?: unknown; finish2?: unknown; start?: unknown; accounts?: unknown };

async function setUp(page: Page, plan: Plan) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([profile, session, plan]) => {
      const hold = () => new Promise(() => undefined);
      let finishes = 0;
      const answer = (v: unknown) => (v === "hold" ? hold() : v);
      window.__nomailerStubOverrides = {
        discoverServer: () => ({
          sessionUrl: session,
          host: "outlook.office365.example.test",
          via: "the mail records of contoso.example.test",
          protocol: "imap",
          servers: [
            { role: "imap", host: "outlook.office365.example.test", port: 993, security: "tls" },
            { role: "smtp", host: "smtp.office365.example.test", port: 587, security: "starttls" },
          ],
          signInProfile: profile,
        }),
        startOAuthSignIn: () => {
          if (plan.start) throw plan.start;
        },
        waitOAuthSignIn: () => answer(plan.wait ?? { ok: true, signedInAs: "minh.tran@contoso.example.test" }),
        finishOAuthSignIn: () => {
          finishes += 1;
          return answer(finishes > 1 && plan.finish2 !== undefined ? plan.finish2 : (plan.finish ?? "hold"));
        },
        ...(plan.accounts ? { listAccounts: plan.accounts } : {}),
      };
    },
    [PROFILE, SESSION, plan] as const,
  );
}

/** Opens Settings, Add account, and step 2 for the synthetic Microsoft address. */
async function stepTwo(page: Page, plan: Plan = {}) {
  await setUp(page, plan);
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByLabel("Email address").fill(ADDR);
  await page.getByLabel("Password").fill("typed at step one");
  await page.getByRole("button", { name: "Continue" }).click();
  return page.getByRole("dialog", { name: "Sign in with Microsoft" });
}

test("ux-62: step 2 asks to sign in on Microsoft's page, with no password field", async ({ page }) => {
  const sheet = await stepTwo(page);
  await expect(sheet.getByText("Add account · step 2 of 2")).toBeVisible();
  await expect(sheet.getByText("Your address belongs to Microsoft 365 or Outlook.com.")).toBeVisible();
  await expect(sheet.locator("[data-oauth-address]")).toContainText(ADDR);
  await expect(sheet.getByRole("button", { name: "Change" })).toBeVisible();
  const found = sheet.locator("[data-oauth-found]");
  await expect(found).toContainText("Microsoft 365 or Outlook.com");
  await expect(found).toContainText("Found through the mail records of contoso.example.test.");
  await expect(found).toContainText("outlook.office365.example.test:993 · SSL/TLS");
  await expect(found).toContainText("smtp.office365.example.test:587 · STARTTLS");
  await expect(found).toContainText("On Microsoft's page, in your browser");
  await expect(sheet.locator("[data-oauth-tip]")).toContainText("Microsoft asks you to sign in on its own page");
  await expect(sheet.getByText("What Microsoft gives NoMailer is kept in the macOS Keychain, never in NoMailer's files.")).toBeVisible();
  await expect(sheet.locator("input[type=password]")).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: "Set up manually…" })).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Sign in with Microsoft" })).toBeFocused();
  await shot(page, "step2");
  // Nothing was sent: the password typed at step 1 is dropped.
  expect(await argsOf(page, "addAccount")).toEqual([]);
  expect(await argsOf(page, "startOAuthSignIn")).toEqual([]);
});

test("ux-62: Sign in with Microsoft waits for the browser; Open the page again and Cancel", async ({ page }) => {
  const sheet = await stepTwo(page, { wait: "hold" });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.locator("[data-oauth-waiting]")).toContainText("Continue in your browser");
  await expect(sheet.locator("[data-oauth-waiting]")).toContainText(
    "Sign in to Microsoft and allow NoMailer to read and send your mail. This window updates when you're done.",
  );
  await expect(sheet.getByText("The page stays valid for 5 minutes.")).toBeVisible();
  await expect(sheet.getByText("Waiting for Microsoft…")).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Open the page again" })).toBeFocused();
  await shot(page, "waiting");
  expect(await argsOf(page, "startOAuthSignIn")).toEqual([[{ server: SESSION, email: ADDR }]]);
  await sheet.getByRole("button", { name: "Open the page again" }).click();
  expect((await argsOf(page, "reopenOAuthSignIn")).length).toBe(1);
  await sheet.getByRole("button", { name: "Cancel" }).click();
  expect((await argsOf(page, "cancelOAuthSignIn")).length).toBe(1);
  await expect(sheet.getByRole("button", { name: "Sign in with Microsoft" })).toBeVisible();
  // Escape while waiting is Cancel too: back to the step, the sheet stays.
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.locator("[data-oauth-waiting]")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sheet.locator("[data-oauth-found]")).toBeVisible();
  expect((await argsOf(page, "cancelOAuthSignIn")).length).toBe(2);
});

test("ux-62: the browser came back, the mailbox is checked, and the account is added", async ({ page }) => {
  const sheet = await stepTwo(page, { finish: "hold" });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  const checking = page.getByRole("dialog", { name: "Checking your mailbox…" });
  await expect(checking.getByText("Microsoft signed you in. NoMailer is opening your mailbox.")).toBeVisible();
  const steps = checking.locator("[data-oauth-checking]");
  await expect(steps).toContainText(`Signed in to Microsoft as ${ADDR}`);
  await expect(steps).toContainText("Opening your mailbox");
  await expect(steps).toContainText("outlook.office365.example.test");
  await expect(steps).toContainText("Checking that you can send");
  await expect(checking.getByText("This takes a few seconds.")).toBeVisible();
  await shot(page, "checking");
  expect(await argsOf(page, "finishOAuthSignIn")).toEqual([[]]);
});

test("ux-62: a finished sign-in closes the sheet like any added account", async ({ page }) => {
  const account = { id: 42, name: ADDR, username: ADDR, isDefault: false, signIn: "oauth" };
  const sheet = await stepTwo(page, { finish: { ok: true, account } });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(page.getByRole("dialog", { name: /Sign in with Microsoft|Checking your mailbox/ })).toHaveCount(0);
});

test("ux-62: an organization that needs an admin's approval gives a link for the admin", async ({ page }) => {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]).catch(() => undefined);
  const sheet = await stepTwo(page, { wait: { ok: false, problem: { kind: "admin_approval", consentUrl: CONSENT } } });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.getByText("Microsoft didn't let NoMailer in yet.")).toBeVisible();
  const box = sheet.locator("[data-oauth-diagram=sun]");
  await expect(box).toContainText("You");
  await expect(box).toContainText("Your admin approves");
  await expect(box).toContainText("Waiting for approval");
  await expect(box).toContainText("Your mailbox");
  await expect(box).toContainText("Your admin must approve NoMailer once. Send them this link.");
  await expect(sheet.getByLabel("Link for your admin")).toHaveValue(CONSENT);
  const mail = sheet.locator("[data-oauth-mail]");
  await expect(mail).toHaveText("Email your admin…");
  expect(await mail.getAttribute("href")).toBe(
    `mailto:?subject=Please%20approve%20NoMailer&body=${encodeURIComponent(CONSENT)}`,
  );
  await expect(sheet.getByRole("button", { name: "Copy link for your admin" })).toBeFocused();
  await expect(sheet.getByRole("button", { name: "Try again" })).toBeVisible();
  await shot(page, "admin");
  await sheet.getByText("Why?").click();
  await expect(box).toContainText("An admin approves NoMailer once for everyone in the organization.");
  await page.evaluate(() => {
    // WebKit headless may refuse the clipboard: record what would be written.
    (window as unknown as { copied: string[] }).copied = [];
    navigator.clipboard.writeText = async (t: string) => {
      (window as unknown as { copied: string[] }).copied.push(t);
    };
  });
  await sheet.getByRole("button", { name: "Copy link for your admin" }).click();
  await expect(sheet.getByText("Link copied")).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual([CONSENT]);
});

test("ux-62: sending turned off offers to add the account without sending", async ({ page }) => {
  const account = { id: 43, name: ADDR, username: ADDR, isDefault: false, signIn: "oauth", sendingOff: true };
  const sheet = await stepTwo(page, {
    finish: { ok: false, problem: { kind: "smtp_off", serverSays: "5.7.139 Authentication unsuccessful (synthetic)" } },
    finish2: { ok: true, account },
  });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.getByText("Your mailbox opened, but sending is turned off.")).toBeVisible();
  const box = sheet.locator("[data-oauth-diagram=sun]");
  await expect(box).toContainText("NoMailer");
  await expect(box).toContainText("Read mail");
  await expect(box).toContainText("Send mail");
  await expect(box).toContainText("Admin can turn on");
  await expect(box).toContainText("You can read mail now. Sending stays off until your admin turns it on.");
  await expect(sheet.getByRole("button", { name: "Add without sending" })).toBeFocused();
  await shot(page, "no-smtp");
  await sheet.getByText("Details").click();
  await expect(box).toContainText("Turned off");
  await expect(box).toContainText("Server says:");
  await sheet.getByRole("button", { name: "Add without sending" }).click();
  await expect(page.getByRole("dialog", { name: "Sign in with Microsoft" })).toHaveCount(0);
  expect(await argsOf(page, "finishOAuthSignIn")).toEqual([[], [{ withoutSending: true }]]);
});

const ERRORS: { name: string; problem: unknown; title: string; text: string; primary: string; extra?: string }[] = [
  {
    name: "cancelled",
    problem: { kind: "cancelled", afterRequest: false },
    title: "Sign-in was cancelled.",
    text: "You closed Microsoft's page or chose not to allow NoMailer. Nothing was added.",
    primary: "Try again",
  },
  {
    name: "cancelled-after-request",
    problem: { kind: "cancelled", afterRequest: true },
    title: "Sign-in was cancelled.",
    text: "Try again once your admin has approved NoMailer.",
    primary: "Try again",
  },
  {
    name: "imap-off",
    problem: { kind: "imap_off", personal: false, serverSays: "AUTHENTICATE failed." },
    title: "This mailbox can't be opened with IMAP.",
    text: "Your organization may have turned off IMAP for your mailbox",
    primary: "Try again",
    extra: "Refused",
  },
  {
    name: "wrong-account",
    problem: { kind: "wrong_account", signedInAs: OTHER, expected: ADDR },
    title: "You signed in as another account",
    text: `You signed in as ${OTHER} instead of ${ADDR}.`,
    primary: `Use ${OTHER}`,
  },
  {
    name: "personal-imap-off",
    problem: { kind: "imap_off", personal: true },
    title: "Turn on IMAP in Outlook.com",
    text: "Outlook.com keeps IMAP off until you turn it on.",
    primary: "Try again",
    extra: "Open Outlook.com",
  },
  {
    name: "network",
    problem: { kind: "network" },
    title: "NoMailer couldn't reach Microsoft.",
    text: "Check your internet connection, then try again.",
    primary: "Try again",
  },
];

for (const e of ERRORS) {
  test(`ux-62: error ${e.name}`, async ({ page }) => {
    const sheet = await stepTwo(page, { wait: { ok: false, problem: e.problem } });
    await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
    const block = sheet.locator("[data-oauth-error]");
    await expect(block).toContainText(e.title);
    await expect(block).toContainText(e.text);
    if (e.extra) await expect(sheet).toContainText(e.extra);
    await expect(sheet.getByRole("button", { name: e.primary })).toBeFocused();
    await shot(page, `error-${e.name}`);
  });
}

test("ux-62: Use the signed-in address adds that account", async ({ page }) => {
  const sheet = await stepTwo(page, { wait: { ok: false, problem: { kind: "wrong_account", signedInAs: OTHER, expected: ADDR } } });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await sheet.getByRole("button", { name: `Use ${OTHER}` }).click();
  await expect(page.getByRole("dialog", { name: "Checking your mailbox…" })).toContainText(`Signed in to Microsoft as ${OTHER}`);
  expect(await argsOf(page, "finishOAuthSignIn")).toEqual([[{ useSignedIn: true }]]);
});

test("ux-62: five minutes without an answer goes back to step 2 with a line", async ({ page }) => {
  const sheet = await stepTwo(page, { wait: { ok: false, problem: { kind: "timeout" } } });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.locator("[data-oauth-timeout]")).toHaveText("The sign-in page wasn't completed. Try again.");
  await expect(sheet.getByRole("button", { name: "Sign in with Microsoft" })).toBeFocused();
  await shot(page, "timeout");
});

test("ux-62: a build without Microsoft sign-in says so", async ({ page }) => {
  const sheet = await stepTwo(page, { wait: { ok: false, problem: { kind: "not_configured" } } });
  await sheet.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(sheet.locator("[data-oauth-error]")).toContainText("Microsoft sign-in isn't available in this build.");
});

test("ux-62: Set up manually… opens the server fields", async ({ page }) => {
  const sheet = await stepTwo(page);
  await sheet.getByRole("button", { name: "Set up manually…" }).click();
  await expect(page.getByRole("dialog", { name: "Enter your server details" })).toBeVisible();
});

test("ux-62: first run shows the Microsoft card", async ({ page }) => {
  await setUp(page, { wait: "hold", accounts: [] });
  await page.goto("/");
  await page.getByLabel("Email address").fill(ADDR);
  await page.getByLabel("Password").fill("typed at step one");
  await page.getByRole("button", { name: "Continue" }).click();
  const card = page.locator(".oauth-card");
  await expect(card.getByRole("heading", { name: "Sign in with Microsoft" })).toBeVisible();
  await expect(card).toContainText("Your address belongs to Microsoft 365 or Outlook.com.");
  await expect(card.locator("[data-oauth-found]")).toContainText("outlook.office365.example.test");
  await expect(card).toContainText("Your browser opens Microsoft's sign-in page. Come back here when it says you're signed in.");
  await expect(card.getByRole("button", { name: "Sign in with Microsoft" })).toBeFocused();
  await shot(page, "onboarding");
  await card.getByRole("button", { name: "Sign in with Microsoft" }).click();
  await expect(card.locator("[data-oauth-waiting]")).toBeVisible();
  await shot(page, "onboarding-waiting");
  await card.getByRole("button", { name: "Cancel" }).click();
  await expect(card.getByRole("button", { name: "Sign in with Microsoft" })).toBeVisible();
});

const ACCOUNT_PROFILE = { ...PROFILE, serviceName: "Microsoft 365" };
const FORM = {
  settings: {
    kind: "imap",
    server: "",
    username: ADDR,
    email: ADDR,
    incoming: { host: "outlook.office365.example.test", port: 993, security: "tls" },
    outgoing: { host: "smtp.office365.example.test", port: 587, security: "starttls" },
    leaveOnServer: false,
    leaveDays: 0,
  },
  kinds: ["imap"],
};

/** One Microsoft account (id 1) and the OAuth answers of `plan`. */
async function oauthAccount(page: Page, plan: Plan & { sendingOff?: boolean } = {}) {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(
    ([profile, form, addr, plan]) => {
      const hold = () => new Promise(() => undefined);
      const answer = (v: unknown) => (v === "hold" ? hold() : v);
      window.__nomailerStubOverrides = {
        listAccounts: () => [
          { id: 1, name: "Contoso", username: addr, isDefault: true, colour: 6, signIn: "oauth", signInProfile: profile, sendingOff: plan.sendingOff ?? false },
        ],
        accountSettings: () => form,
        startOAuthSignIn: () => undefined,
        waitOAuthSignIn: () => answer(plan.wait ?? { ok: true, signedInAs: addr }),
        finishOAuthSignIn: () => answer(plan.finish ?? "hold"),
      };
    },
    [ACCOUNT_PROFILE, FORM, ADDR, plan] as const,
  );
}

test("ux-62: the Server tab of a Microsoft account is read-only with Sign in again…", async ({ page }) => {
  await oauthAccount(page, { sendingOff: true });
  await page.goto("/?window=settings&page=accounts");
  await expect(page.locator("[data-status-line='1']")).toHaveText("Can't send");
  await page.locator("[data-open-details='1']").click();
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await sheet.getByRole("tab", { name: "Server" }).click();
  const group = sheet.locator("[data-signin-group]");
  await expect(group).toContainText(`Microsoft · ${ADDR}`);
  await expect(group.locator("[data-signin-status]")).toHaveText("Signed in");
  await expect(group).toContainText("Use it after a password change, or to sign in with another Microsoft account.");
  await expect(sheet.locator("[data-server-summary]")).toContainText("IMAP and SMTP · Microsoft 365");
  await expect(sheet.locator("[data-server-line=incoming]")).toHaveText("outlook.office365.example.test · 993 · SSL/TLS");
  await expect(sheet.locator("[data-server-line=outgoing]")).toHaveText("smtp.office365.example.test · 587 · STARTTLS");
  await expect(sheet.locator("[data-sending-off]")).toHaveText("Turned off by your organization");
  await expect(sheet.locator("[data-oauth-servers-note]")).toHaveText(
    "These are Microsoft's servers. They can't be changed for an account that signs in with Microsoft.",
  );
  await expect(sheet.locator("input")).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: /Check against published settings|Test|Save/ })).toHaveCount(0);
  await shot(page, "server-tab");
  await sheet.getByRole("tab", { name: "Remove" }).click();
  await expect(sheet.locator("[data-remove-oauth]")).toHaveText("The sign-in Microsoft gave NoMailer, kept in the system keychain");
  await expect(sheet.locator("[data-remove-oauth-access]")).toContainText("NoMailer's access in your Microsoft account.");
  await shot(page, "remove-tab");
});

test("ux-62: an expired sign-in in Account details, and Sign in again waits in the sheet", async ({ page }) => {
  await oauthAccount(page, { wait: "hold" });
  await page.goto("/?window=settings#password-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await expect(sheet.getByRole("tab", { name: "Server" })).toHaveAttribute("aria-selected", "true");
  await expect(sheet.locator("[data-details-sync]")).toContainText("Can't sign in");
  await expect(sheet.locator("[data-signin-status]")).toHaveText("Can't sign in");
  const box = sheet.locator("[data-oauth-diagram=bad]");
  await expect(box).toContainText("Mail kept here");
  await expect(box).toContainText("Microsoft sign-in");
  await expect(box).toContainText("Expired");
  await expect(box).toContainText("Sign in again to keep Contoso syncing. Nothing is lost.");
  await expect(sheet.locator(".as-foot")).toContainText("Signing in again opens your browser.");
  await expect(sheet.locator("[data-sign-in-again]")).toBeFocused();
  await shot(page, "signin-error");
  await box.getByText("Why?").click();
  await expect(box).toContainText("You changed your password.");
  await sheet.locator("[data-sign-in-again-foot]").click();
  await expect(sheet.locator("[data-signin-status]")).toHaveText("Waiting for your browser…");
  await expect(sheet.locator("[data-oauth-waiting]")).toContainText(
    `Continue in your browser. Sign in to Microsoft as ${ADDR}. This sheet updates when you're done.`,
  );
  await expect(sheet.getByRole("button", { name: "Open the page again" })).toBeFocused();
  await shot(page, "signin-waiting");
  expect(await argsOf(page, "startOAuthSignIn")).toEqual([[{ accountId: 1 }]]);
  await sheet.getByRole("button", { name: "Cancel" }).click();
  expect((await argsOf(page, "cancelOAuthSignIn")).length).toBe(1);
  await expect(sheet.locator("[data-signin-status]")).toHaveText("Can't sign in");
});

test("ux-62: signing in again from Account details clears the error", async ({ page }) => {
  await oauthAccount(page, { finish: { ok: true, account: { id: 1, name: "Contoso", username: ADDR, isDefault: true } } });
  await page.goto("/?window=settings#password-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await sheet.locator("[data-sign-in-again-foot]").click();
  await expect(sheet.locator("[data-settings-note]")).toHaveText("Signed in. Contoso is syncing again.");
  await expect(sheet.locator("[data-signin-status]")).toHaveText("Signed in");
});

test("ux-62: a wrong account when signing in again is an error and changes nothing", async ({ page }) => {
  await oauthAccount(page, { wait: { ok: false, problem: { kind: "wrong_account", signedInAs: OTHER, expected: ADDR } } });
  await page.goto("/?window=settings#password-1");
  const sheet = page.getByRole("dialog", { name: "Account details" });
  await sheet.locator("[data-sign-in-again-foot]").click();
  await expect(sheet.locator("[data-oauth-error]")).toContainText(`You signed in as ${OTHER} instead of ${ADDR}.`);
  expect(await argsOf(page, "finishOAuthSignIn")).toEqual([]);
});

test("ux-62: the main window's banner signs in again in the browser", async ({ page }) => {
  await oauthAccount(page, { wait: "hold" });
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.evaluate(() =>
    window.__nomailerStub?.emit("onSyncError", { accountId: 1, error: { kind: "auth", message: "Sign-in expired." } }),
  );
  const banner = page.locator("[data-oauth-banner=expired]");
  await expect(banner).toContainText("Contoso needs you to sign in to Microsoft again.");
  await expect(banner).toContainText("Contoso is not syncing. Your changes are kept and sent once you sign in.");
  await expect(banner.getByRole("button", { name: "Account details…" })).toBeVisible();
  await expect(banner.getByRole("button", { name: "Check server settings…" })).toHaveCount(0);
  await shot(page, "banner");
  await banner.getByRole("button", { name: "Sign in again…" }).click();
  const waiting = page.locator("[data-oauth-banner=waiting]");
  await expect(waiting).toContainText("Continue in your browser…");
  await expect(waiting).toContainText("Sign in to Microsoft. This message goes away when you're done.");
  await shot(page, "banner-waiting");
  expect(await argsOf(page, "startOAuthSignIn")).toEqual([[{ accountId: 1 }]]);
  // It opens the browser, not Settings.
  expect(await argsOf(page, "openSettings")).toEqual([]);
  await waiting.getByRole("button", { name: "Open the page again" }).click();
  expect((await argsOf(page, "reopenOAuthSignIn")).length).toBe(1);
  await waiting.getByRole("button", { name: "Cancel" }).click();
  await expect(banner).toBeVisible();
  expect((await argsOf(page, "cancelOAuthSignIn")).length).toBe(1);
});
