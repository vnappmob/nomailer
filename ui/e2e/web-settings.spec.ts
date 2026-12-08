/**
 * The web client's Settings dialog, automatic replies, rules, the problem
 * report and signing in again (card p4-08). They run the UI against the stub
 * bridge with the properties the web bridge reports (no Settings window, the
 * pages it cannot back), so they check the UI's use of the bridge; the wasm
 * functions are covered by Rust tests and the web bridge's glue by Node
 * tests. A real browser session is listed as unverified in
 * docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls } from "./helpers";

interface Recorded {
  method: string;
  args: unknown[];
}

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** What the web bridge reports about Settings, on top of the stub's synthetic data. */
async function asWeb(page: Page, extra: Record<string, unknown> = {}) {
  await page.addInitScript((more) => {
    window.__nomailerStubProps = {
      hasComposerWindow: false,
      "calendar.reminders.inPage": true,
      "settings.window": false,
      "settings.hiddenPages": ["general", "notifications", "privacy", "import"],
      "settings.hidden": ["rename-account", "default-account", "updates", "licences"],
      "settings.passwordsKept": "memory",
      ...more,
    };
  }, extra);
}

async function openSettings(page: Page) {
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog).toBeVisible();
  return dialog;
}

test("Settings open in a dialog with only the pages the web client backs, and Escape closes it", async ({ page }) => {
  await asWeb(page);
  await page.goto("/");
  await expect(page.getByRole("button", { name: "More", exact: true })).toBeVisible();
  // PST import is desktop only: the More menu leaves it out.
  await page.getByRole("button", { name: "More", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Import data files…" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  const dialog = await openSettings(page);
  const nav = dialog.getByRole("navigation", { name: "Settings" });
  for (const shown of ["Accounts", "Appearance", "Signatures", "Automatic replies", "Rules", "Diagnostics", "About NoMailer"]) {
    await expect(nav.getByRole("button", { name: shown, exact: true })).toBeVisible();
  }
  for (const hidden of ["General", "Notifications", "Privacy", "Import data files"]) {
    await expect(nav.getByRole("button", { name: hidden, exact: true })).toHaveCount(0);
  }
  // The settings search leaves the hidden pages out too.
  await dialog.getByRole("searchbox", { name: "Search settings" }).fill("privacy");
  await expect(dialog.getByRole("status")).toHaveText(/No settings match/);
  // The first Escape clears the search, the second closes the dialog.
  await page.keyboard.press("Escape");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Accounts", exact: true }).focus();
  await expect(dialog.getByText(/stay in the tab's memory only/)).toBeVisible();
  await dialog.locator("[data-open-details]").first().click();
  const details = page.getByRole("dialog", { name: "Account details" });
  await expect(details.getByLabel("Account name", { exact: true })).toBeDisabled();
  await details.getByRole("tab", { name: "Server" }).click();
  await expect(details.getByLabel("Password")).toBeVisible();
  await expect(details).toContainText("kept in this tab's memory only");
  await page.keyboard.press("Escape");
  await expect(details).toHaveCount(0);
  await dialog.getByRole("button", { name: "About NoMailer", exact: true }).click();
  await expect(dialog.getByText("Core version")).toBeVisible();
  await expect(dialog.getByText("Updates", { exact: true })).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Open-source Licences" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  // The page's address is not changed by the dialog, and no window was asked for.
  expect(new URL(page.url()).hash).toBe("");
  expect(await calls(page)).not.toContain("openSettings");
});

test("automatic replies are saved through the bridge from the dialog", async ({ page }) => {
  await asWeb(page);
  await page.goto("/");
  const dialog = await openSettings(page);
  await dialog.getByRole("button", { name: "Automatic replies", exact: true }).click();
  await dialog.getByRole("button", { name: "Change…" }).click();
  const editor = page.getByRole("dialog", { name: "Automatic replies" });
  await editor.getByRole("radio", { name: "Send automatic replies", exact: true }).check();
  await editor.getByLabel("Subject (optional)").fill("Away");
  await editor.getByLabel("Message").fill("Back on Monday.");
  await editor.getByRole("button", { name: "OK" }).click();
  await expect(editor).toBeHidden();
  await expect.poll(() => argsOf(page, "setAutoReplies")).toHaveLength(1);
  const [[accountId, fields]] = (await argsOf(page, "setAutoReplies")) as [number, Record<string, unknown>][];
  expect(accountId).toBe(1);
  expect(fields).toMatchObject({ enabled: true, subject: "Away", message: "Back on Monday." });
  // Escape in the editor closed only the editor; the Settings dialog stays.
  await expect(dialog).toBeVisible();
});

test("a rule created from a message is saved and run now on the folder", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      countRuleMatches: { matched: 2, changed: 0, failed: 0 },
      runRuleNow: { matched: 2, changed: 2, failed: 0 },
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click({ button: "right" });
  // Create rule… is under More › (card ux-112).
  await page.getByRole("menuitem", { name: /^More/ }).click();
  await page.getByRole("menuitem", { name: "Create rule…" }).click();
  const editor = page.getByRole("dialog", { name: /Create rule/ });
  await editor.getByLabel("Rule name").fill("Weekly report");
  await editor.getByLabel("Mark as read").check();
  // The count comes from the stored messages of the folder, after a short pause.
  const runNow = editor.getByRole("checkbox", { name: /Also run this rule now/ });
  await expect(editor.getByText("(2 match)")).toBeVisible();
  await runNow.check();
  await editor.getByRole("button", { name: "OK" }).click();
  await expect(editor).toBeHidden();
  await expect.poll(() => calls(page)).toContain("runRuleNow");
  const [[, , , rows]] = (await argsOf(page, "setRules")) as [number, string, string | null, { rule: { name: string } | null }[]][];
  expect(rows.map((r) => r.rule?.name)).toContain("Weekly report");
  await expect(page.getByText(/Ran it on 2 messages/)).toBeVisible();
});

test("the problem report is previewed and saved as a download", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { saveProblemReport: "nomailer-problem-report.txt" };
  });
  await page.goto("/");
  const dialog = await openSettings(page);
  await dialog.getByRole("button", { name: "Diagnostics", exact: true }).click();
  await dialog.getByRole("button", { name: "Save problem report…" }).click();
  const report = page.getByRole("dialog", { name: "Problem report" });
  await expect(report.getByText("Synthetic report")).toBeVisible();
  await report.getByRole("button", { name: "Save report…" }).click();
  await expect(report.getByText("Saved as nomailer-problem-report.txt.")).toBeVisible();
  expect(await argsOf(page, "saveProblemReport")).toEqual([["Synthetic report"]]);
});

test("an account that signed in through the server signs in again instead of taking a password", async ({ page }) => {
  await asWeb(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const props = window.__nomailerStubProps as Record<string, unknown>;
    props.oauth = {
      signIn: () => {
        w.__signInStarted = true;
        return Promise.resolve();
      },
      resume: () => Promise.resolve(null),
      hasAccount: () => true,
      signedIn: () => true,
      signOut: () => Promise.resolve(),
    };
    window.__nomailerStubOverrides = {
      listAccounts: [{ id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, signIn: "server" }],
    };
  });
  await page.goto("/");
  const dialog = await openSettings(page);
  await dialog.locator("[data-open-details]").first().click();
  await page.getByRole("dialog", { name: "Account details" }).getByRole("tab", { name: "Server" }).click();
  await page.getByRole("button", { name: "Sign in again…" }).click();
  const group = page.getByRole("group", { name: "Sign in again as pilot@example.test" });
  await expect(group.getByText(/changes that have not reached the server yet are lost/)).toBeVisible();
  await expect(page.getByLabel("Password", { exact: true })).toHaveCount(0);
  await group.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as Record<string, unknown>).__signInStarted)).toBe(true);
  expect(await calls(page)).not.toContain("updatePassword");
});

test("the desktop keeps its Settings window", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings…/ }).click();
  await expect.poll(() => calls(page)).toContain("openSettings");
  await expect(page.getByRole("dialog", { name: "Settings" })).toHaveCount(0);
});
