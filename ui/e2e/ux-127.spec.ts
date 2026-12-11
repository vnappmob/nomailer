/**
 * Card ux-127 (D104): Report a problem to the support contact, as the
 * approved screens `rp-entry-window`, `rp-entry-tray`, `rp-dialog`,
 * `rp-from-error`, `rp-preview`, `rp-sent`, `rp-no-contact`, `rp-cant-send`
 * and `rp-settings` show ("P2: report a problem to the support contact" in
 * docs/02-architecture.md). Two synthetic accounts, Work and Personal.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const SHOTS = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env
  .NOMAILER_UX127_SHOTS;

/** Saves a screenshot in light and dark when `NOMAILER_UX127_SHOTS` names a directory (the card's review). */
async function shoot(page: Page, name: string) {
  if (!SHOTS) return;
  for (const theme of ["light", "dark"]) {
    await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` });
  }
  await page.evaluate(() => document.documentElement.removeAttribute("data-theme"));
}

const AUTH = { kind: "auth", message: "The server refused the username or password." };

/**
 * Work (1) and Personal (2). `personalAuth`: Personal's waiting change was
 * refused for its password. `notSent`: a message from Work was not sent.
 */
async function setup(
  page: Page,
  o: { personalAuth?: boolean; notSent?: boolean; workOff?: boolean; contact?: string; outbox?: "sent" | "kept"; personalFirst?: boolean } = {},
) {
  await pinClock(page);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(
    ({ o, auth }) => {
      let queued: number | null = null;
      let listed = 0;
      const failed = (id: number, subject: string, errorKind: string | null, error: string) => ({
        draftId: id,
        subject,
        to: [{ name: "Lan Nguyen", email: "lan@example.test" }],
        sending: true,
        failed: true,
        attempts: 5,
        error,
        errorKind,
        sendAt: null,
        held: false,
        cancelling: false,
      });
      window.__nomailerStubOverrides = {
        ...window.__nomailerStubOverrides,
        listAccounts: [
          { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: !o.personalFirst, calendar: true, contacts: true, sendingOff: o.workOff ?? false },
          { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: o.personalFirst ?? false, calendar: true, contacts: true },
        ],
        supportContact: o.contact ?? "support@example.test",
        previewProblemReport: "NoMailer problem report\nAccount 1: first sync done, 14 folders\nAccount 2: first sync done, 9 folders\n",
        sendProblemReport: () => {
          queued = 777;
          return 777;
        },
        listOutbox: (account: number) => {
          const items = [];
          if (account === 1 && o.notSent) items.push(failed(5, "Re: Q4 vendor review", "other", "The server refused the message."));
          if (account === 2 && o.personalAuth) items.push(failed(6, "Weekend", "auth", auth.message));
          if (account === 1 && queued !== null) {
            listed += 1;
            // The queue sends it: the next listing no longer has it, unless the test keeps it.
            if (o.outbox === "kept" || listed === 1) {
              items.push({ ...failed(queued, "NoMailer problem report", null, ""), failed: false, attempts: 0, error: null });
            } else queued = null;
          }
          return items;
        },
      };
    },
    { o, auth: AUTH },
  );
}

async function openInbox(page: Page) {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

async function openFromMore(page: Page) {
  await page.getByRole("button", { name: "More", exact: true }).first().click();
  await page.getByRole("menuitem", { name: "Report a problem…" }).click();
  return page.getByRole("dialog", { name: "Report a problem" });
}

test("More offers Report a problem in place of Save problem report", async ({ page }) => {
  await setup(page, { notSent: true });
  await openInbox(page);
  await page.getByRole("button", { name: "More", exact: true }).first().click();
  await expect(page.getByRole("menuitem", { name: "Report a problem…" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: /Save problem report/ })).toHaveCount(0);
  await shoot(page, "rp-entry-window");
});

test("rp-dialog: From, To, About, What happened and the report option", async ({ page }) => {
  await setup(page);
  await openInbox(page);
  const dialog = await openFromMore(page);
  await expect(dialog).toHaveClass(/dlg-m/);
  await expect(dialog.getByText("Your message goes to your support contact from your own mail account. A copy is kept in Sent Items.")).toBeVisible();
  const from = dialog.getByLabel("From");
  await expect(from).toHaveValue("1");
  await expect(from.locator("option")).toHaveText(["Work (minh.tran@example.test)", "Personal (minh@home.example.test)"]);
  await expect(dialog.locator("[data-rp-to]")).toHaveText("Support <support@example.test>");
  await expect(dialog.getByLabel("About").locator("option:checked")).toHaveText("Something else");
  await expect(dialog.getByLabel("What happened?")).toBeFocused();
  await expect(dialog.getByLabel("Include the problem report")).toBeChecked();
  await expect(dialog.getByRole("button")).toHaveText(["Preview…", "Save to file…", "Cancel", "Send"]);
  await dialog.getByLabel("What happened?").fill("Messages I send from Work stay in the Outbox.");
  await shoot(page, "rp-dialog");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  expect(await calls(page)).not.toContain("sendProblemReport");
});

test("rp-sent: Send queues the report and the toast follows the queue", async ({ page }) => {
  await setup(page);
  await openInbox(page);
  const dialog = await openFromMore(page);
  await dialog.getByLabel("What happened?").fill("Reading works, sending does not.");
  await dialog.getByRole("button", { name: "Send" }).click();
  await expect(dialog).toBeHidden();
  expect(await argsOf(page, "sendProblemReport")).toEqual([
    [
      {
        accountId: 1,
        about: null,
        description: "Reading works, sending does not.",
        report: "NoMailer problem report\nAccount 1: first sync done, 14 folders\nAccount 2: first sync done, 9 folders\n",
      },
    ],
  ]);
  // The Outbox lists it while it waits; once the queue has sent it, the toast says so.
  await page.evaluate(() => window.__nomailerStub?.emit("onQueueChanged"));
  await expect(page.getByRole("status").filter({ hasText: "Report sent to Support. A copy is in Sent Items." })).toBeVisible({ timeout: 10_000 });
  await shoot(page, "rp-sent");
});

test("rp-sent offline: the report waits in the Outbox", async ({ page, context }) => {
  await setup(page);
  await openInbox(page);
  await context.setOffline(true);
  const dialog = await openFromMore(page);
  await dialog.getByLabel("Include the problem report").uncheck();
  await page.keyboard.press(process.platform === "darwin" ? "Meta+Enter" : "Control+Enter");
  await expect(dialog).toBeHidden();
  expect((await argsOf(page, "sendProblemReport"))[0]?.[0]).toMatchObject({ report: null, description: "" });
  await expect(page.getByRole("status").filter({ hasText: "You’re offline. Your report is in the Outbox and is sent when you reconnect." })).toBeVisible();
  await context.setOffline(false);
});

test("rp-preview: the attached report, read only, Close only", async ({ page }) => {
  await setup(page);
  await openInbox(page);
  const dialog = await openFromMore(page);
  await dialog.getByRole("button", { name: "Preview…" }).click();
  const preview = page.getByRole("dialog", { name: "Problem report" });
  await expect(preview).toHaveClass(/dlg-l/);
  await expect(preview).toContainText("This is exactly what is attached to your message, as nomailer-problem-report.txt.");
  await expect(preview.locator("pre")).toContainText("Account 2: first sync done, 9 folders");
  await expect(preview.getByRole("button")).toHaveText(["Close"]);
  await shoot(page, "rp-preview");
  await page.keyboard.press("Escape");
  await expect(preview).toBeHidden();
  await expect(dialog).toBeVisible();
});

test("rp-from-error: Report this problem chooses the sign-in and sends from another account", async ({ page }) => {
  // Personal is the default account, so its Inbox opens with its sign-in card.
  await setup(page, { personalAuth: true, personalFirst: true });
  await openInbox(page);
  const banner = page.locator(".signin-banner");
  await expect(banner).toBeVisible();
  await banner.getByRole("button", { name: "Report this problem" }).click();
  const dialog = page.getByRole("dialog", { name: "Report a problem" });
  await expect(dialog.getByLabel("About").locator("option:checked")).toHaveText("Personal can’t sign in");
  await expect(dialog.getByLabel("About").locator("optgroup")).toHaveAttribute("label", "Problems NoMailer has now");
  await expect(dialog.getByLabel("From")).toHaveValue("1");
  await expect(dialog.locator("[data-rp-from-note]")).toHaveText("Personal can’t send until you sign in again, so the report goes from Work.");
  await shoot(page, "rp-from-error");
  await dialog.getByLabel("From").selectOption("2");
  await expect(dialog.locator("[data-rp-from-note]")).toHaveText("Personal can’t send right now; the report waits in the Outbox until it can.");
  await dialog.getByLabel("From").selectOption("1");
  await dialog.getByRole("button", { name: "Send" }).click();
  expect((await argsOf(page, "sendProblemReport"))[0]?.[0]).toMatchObject({
    accountId: 1,
    about: { label: "Personal can’t sign in", kind: "signIn", accountId: 2 },
  });
});

test("the Outbox's Report chooses the message not sent", async ({ page }) => {
  await setup(page, { notSent: true });
  await openInbox(page);
  await page.locator("[data-outbox-report]").first().click();
  const dialog = page.getByRole("dialog", { name: "Report a problem" });
  await expect(dialog.getByLabel("About").locator("option:checked")).toHaveText("A message from Work wasn’t sent");
});

test("rp-no-contact: without a support contact only Save to file", async ({ page }) => {
  await setup(page, { contact: "" });
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { ...window.__nomailerStubOverrides, saveProblemReport: "nomailer-problem-report.txt" };
  });
  await openInbox(page);
  const dialog = await openFromMore(page);
  await expect(dialog.locator("[data-rp-no-contact]")).toContainText("No support contact is set.");
  await expect(dialog.getByLabel("From")).toHaveCount(0);
  await expect(dialog.locator("[data-rp-to]")).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Send" })).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Set a support contact…" })).toBeVisible();
  await shoot(page, "rp-no-contact");
  await dialog.getByLabel("What happened?").fill("It stopped.");
  await dialog.getByRole("button", { name: "Save to file…" }).click();
  await expect(dialog.getByText("Saved as nomailer-problem-report.txt.")).toBeVisible();
  const [text, about, description] = (await argsOf(page, "saveProblemReport"))[0] ?? [];
  expect(text).toContain("NoMailer problem report");
  expect(about).toBeNull();
  expect(description).toBe("It stopped.");
});

test("rp-cant-send: no account can send, Send is disabled", async ({ page }) => {
  await setup(page, { personalAuth: true, workOff: true });
  await openInbox(page);
  const dialog = await openFromMore(page);
  await expect(dialog.locator("[data-rp-cant-send]")).toContainText("None of your accounts can send mail right now.");
  await expect(dialog.getByRole("button", { name: "Send" })).toBeDisabled();
  await expect(dialog.getByLabel("From")).toBeDisabled();
  await expect(dialog.getByRole("button", { name: "Save to file…" })).toBeEnabled();
  await shoot(page, "rp-cant-send");
});

test("rp-entry-tray: the tray's Report a problem opens the dialog", async ({ page }) => {
  await setup(page);
  await openInbox(page);
  await expect.poll(() => calls(page)).toContain("onTrayCommand");
  await page.evaluate(() => window.__nomailerStub?.emit("onTrayCommand", "reportProblem"));
  await expect(page.getByRole("dialog", { name: "Report a problem" })).toBeVisible();
});

test("rp-settings: the Support contact is checked and saved when the field is left", async ({ page }) => {
  await setup(page, { contact: "" });
  await page.goto("/?window=settings#diagnostics");
  await expect(page.getByRole("heading", { name: "Diagnostics" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Support" })).toBeVisible();
  const field = page.getByLabel("Support contact");
  await expect(page.getByText("Leave empty to only save reports to a file.")).toBeVisible();
  await field.fill("support");
  await field.blur();
  await expect(page.getByRole("alert")).toHaveText("Enter an email address, for example support@example.test.");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  expect(await calls(page)).not.toContain("setSupportContact");
  await field.fill("support@example.test");
  await field.blur();
  await expect.poll(() => argsOf(page, "setSupportContact")).toEqual([["support@example.test"]]);
  await expect(page.getByRole("button", { name: "Report a problem…" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Save problem report…" })).toBeVisible();
  await shoot(page, "rp-settings");
  await page.getByRole("button", { name: "Report a problem…" }).click();
  await expect.poll(() => calls(page)).toContain("openReportProblem");
});

test("Set a support contact… opens Diagnostics with the field focused", async ({ page }) => {
  await page.goto("/?window=settings#support");
  await expect(page.getByLabel("Support contact")).toBeFocused();
});

test("ux-80: a server's error notice opens the dialog with it chosen", async ({ page }) => {
  await setup(page);
  await page.addInitScript(() => {
    const o = window.__nomailerStubOverrides ?? {};
    window.__nomailerStubOverrides = {
      ...o,
      listAccounts: [
        ...(o.listAccounts as unknown[]),
        {
          id: 51,
          name: "Team DAV",
          username: "me@dav.example.test",
          isDefault: false,
          calendar: true,
          contacts: true,
          mail: false,
          host: "dav.example.test",
          dav: { calendars: "https://dav.example.test/c/", contacts: "https://dav.example.test/a/", address: "me@dav.example.test", via: "srv" },
        },
      ],
      davSyncStates: [{ accountId: 51, syncing: false, first: true, error: "other", checkedAt: Date.now() }],
      "calendar.listCalendars": (account: number) =>
        account === 1 ? [{ id: 1, name: "Family", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false }] : [],
    };
  });
  await openInbox(page);
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const block = page.locator('[data-dav-empty="51"]');
  await block.getByRole("button", { name: "Report a problem…" }).click();
  const dialog = page.getByRole("dialog", { name: "Report a problem" });
  await expect(dialog.getByLabel("About").locator("option:checked")).toHaveText("Team DAV’s server answered with an error");
  expect(await calls(page)).not.toContain("openSettings");
});
