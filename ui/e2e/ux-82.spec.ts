/**
 * Card ux-82: pairing a calendars and contacts account with a mail account
 * after it was added, and on the server URL path of Add account ("Pairing
 * after adding" in docs/02-architecture.md; approved screens
 * `settings-add-account-dav-manual-pair`, `settings-acct-sheet-dav-pair`,
 * `settings-acct-sheet-dav-unpair`, `settings-dav-pair-effects` and
 * `settings-acct-sheet-general-dav-offer`). The stub bridge answers with
 * synthetic accounts on `example.test`; the pairing is kept in the page.
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

const SHOTS = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env
  .NOMAILER_UX82_SHOTS;

/** Saves a screenshot in light and dark when `NOMAILER_UX82_SHOTS` names a directory (the card's review). */
async function shoot(page: Page, name: string) {
  if (!SHOTS) return;
  for (const theme of ["light", "dark"]) {
    await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
    await page.waitForTimeout(100);
    await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` });
  }
  await page.evaluate(() => document.documentElement.removeAttribute("data-theme"));
}

/**
 * Work and Personal (IMAP, no calendars), and a calendars and contacts
 * account on `cal.home.example.test` with the address of Personal, paired
 * as `paired` says. `refuse` makes the shared password fail.
 */
async function setup(page: Page, opts: { pairedWith?: number | null; pairedSecret?: boolean; refuse?: boolean; address?: string } = {}) {
  await pinClock(page);
  await page.addInitScript((o) => {
    const address = o.address ?? "minh@home.example.test";
    const state = { pairedWith: o.pairedWith ?? null, pairedSecret: o.pairedSecret ?? false, colour: 5 };
    const mail = (id: number, name: string, username: string, colour: number) => ({
      id,
      name,
      username,
      isDefault: id === 1,
      calendar: false,
      contacts: false,
      colour,
    });
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      listAccounts: () => [
        mail(1, "Work", "minh.tran@example.test", 1),
        mail(2, "Personal", "minh@home.example.test", 2),
        {
          id: 5,
          name: address,
          username: address,
          isDefault: false,
          calendar: true,
          contacts: true,
          mail: false,
          host: "cal.home.example.test",
          colour: state.colour,
          pairedWith: state.pairedWith,
          pairedSecret: state.pairedSecret,
          dav: {
            calendars: "https://cal.home.example.test/dav/cal/u/",
            contacts: "https://cal.home.example.test/dav/card/u/",
            address,
            via: "manual",
          },
        },
      ],
      setDavPairing: (_id: number, mailId: number | null, same: boolean) => {
        if (same && o.refuse) throw { kind: "auth", message: "The server refused the password." };
        if (mailId !== null && mailId !== state.pairedWith) state.colour = mailId;
        state.pairedWith = mailId;
        state.pairedSecret = mailId !== null && same;
        return undefined;
      },
    };
  }, opts);
}

const sheetOf = (page: Page) => page.getByRole("dialog", { name: "Account details" });
const davRow = (page: Page) => page.locator("[data-account-row]").filter({ hasText: "cal.home.example.test" }).first();

async function openDav(page: Page) {
  await page.goto("/?window=settings&page=accounts");
  await davRow(page).click();
  await expect(sheetOf(page)).toBeVisible();
  return sheetOf(page);
}

test("a standalone account pairs from its General tab, keeping its own password", async ({ page }) => {
  await setup(page);
  const sheet = await openDav(page);
  const select = sheet.getByLabel("Paired with");
  await expect(select).toHaveValue("");
  // The mail account with the same address comes first, marked.
  await expect(select.locator("option")).toHaveText([
    "None (separate account)",
    "Personal · minh@home.example.test (same address)",
    "Work · minh.tran@example.test",
  ]);
  await expect(page.locator("[data-dav-pair-save]")).toHaveCount(0);
  await select.selectOption("2");
  const effects = sheet.locator("[data-dav-pair-effects]");
  await expect(effects).toContainText("It moves under Personal in Accounts, Calendar and Contacts.");
  await expect(effects).toContainText("It takes the colour of Personal. Each calendar keeps its own colour.");
  await expect(effects).toContainText("Meeting invitations from its calendars are sent from minh@home.example.test through Personal.");
  const same = sheet.getByRole("checkbox", { name: /Use the same password as Personal/ });
  await expect(same).not.toBeChecked();
  await expect(sheet.getByText("Off: this account keeps its own saved password.")).toBeVisible();
  await expect(sheet.getByText("Not paired yet. Save applies it.")).toBeVisible();
  await shoot(page, "settings-acct-sheet-dav-pair");
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => argsOf(page, "setDavPairing")).toEqual([[5, 2, false]]);
  await expect(sheet.locator("[data-dav-pair-effects]")).toHaveCount(0);
  await expect(sheet.getByText("Changes on this tab are saved as you make them.")).toBeVisible();
  // Listed under Personal now.
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-paired-row='2']")).toHaveCount(1);
  await shoot(page, "settings-dav-pair-effects-accounts");
});

test("Discard changes puts the choice back without saving", async ({ page }) => {
  await setup(page);
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("1");
  await sheet.getByRole("button", { name: "Discard changes" }).click();
  await expect(sheet.getByLabel("Paired with")).toHaveValue("");
  expect(await argsOf(page, "setDavPairing")).toEqual([]);
});

test("the shared password is sent with the pairing, and a refusal shows under the box", async ({ page }) => {
  await setup(page, { refuse: true });
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("2");
  await sheet.getByRole("checkbox", { name: /Use the same password as Personal/ }).check();
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect(sheet.locator("[data-dav-pair-error]")).toHaveText(
    "cal.home.example.test didn't accept the password of Personal. Clear the box to keep this account's own password.",
  );
  expect(await argsOf(page, "setDavPairing")).toEqual([[5, 2, true]]);
  // Still a draft: nothing was stored.
  await expect(sheet.getByText("Not paired yet. Save applies it.")).toBeVisible();
});

test("unpairing a shared password asks first and says what happens", async ({ page }) => {
  await setup(page, { pairedWith: 2, pairedSecret: true });
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("");
  await expect(sheet.getByText("Paired with Personal until you save.")).toBeVisible();
  await sheet.getByRole("button", { name: "Save" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Unpair from Personal?" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("Calendars and contacts on cal.home.example.test keep working. Nothing on the server changes.");
  await expect(dialog).toContainText("It keeps its current colour.");
  await expect(dialog.locator("[data-unpair-password]")).toContainText(
    "it uses the password of Personal now. NoMailer saves that password as its own, so a later change to Personal won't reach it.",
  );
  await expect(dialog.locator("[data-unpair-invitations]")).toHaveText("Invitations: still sent through Personal, because it has the same address.");
  await expect(dialog.getByRole("button", { name: "Unpair" })).not.toHaveClass(/danger/);
  await shoot(page, "settings-acct-sheet-dav-unpair");
  await dialog.getByRole("button", { name: "Unpair" }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => argsOf(page, "setDavPairing")).toEqual([[5, null, false]]);
  await expect(sheet.getByLabel("Paired with")).toHaveValue("");
});

test("Cancel in the confirmation puts the pairing back", async ({ page }) => {
  await setup(page, { pairedWith: 2, pairedSecret: true });
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("");
  await sheet.getByRole("button", { name: "Save" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Cancel" }).click();
  await expect(sheet.getByLabel("Paired with")).toHaveValue("2");
  expect(await argsOf(page, "setDavPairing")).toEqual([]);
});

test("unpairing an own password from a mail account of the same address does not ask", async ({ page }) => {
  await setup(page, { pairedWith: 2, pairedSecret: false });
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("");
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => argsOf(page, "setDavPairing")).toEqual([[5, null, false]]);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
});

test("unpairing when no mail account has the address says invitations can't be sent", async ({ page }) => {
  await setup(page, { pairedWith: 1, address: "minh@cal.example.test" });
  const sheet = await openDav(page);
  await sheet.getByLabel("Paired with").selectOption("");
  await sheet.getByRole("button", { name: "Save" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Unpair from Work?" });
  await expect(dialog.locator("[data-unpair-password]")).toHaveCount(0);
  await expect(dialog.locator("[data-unpair-invitations]")).toHaveText(
    "Invitations: you can't send them from its calendars until you pair it with a mail account.",
  );
});

test("the Server tab names the pairing and Change… opens the General tab at it", async ({ page }) => {
  await setup(page, { pairedWith: 2 });
  const sheet = await openDav(page);
  await sheet.getByRole("tab", { name: "Server" }).click();
  await expect(sheet.locator("[data-dav-paired-with]")).toContainText("Personal · minh@home.example.test");
  await sheet.getByRole("button", { name: "Change…" }).click();
  await expect(sheet.getByRole("tab", { name: "General" })).toHaveAttribute("aria-selected", "true");
  await expect(sheet.getByLabel("Paired with")).toBeFocused();
});

test("the mail account with the same address offers Pair, which pairs at once", async ({ page }) => {
  await setup(page);
  await page.goto("/?window=settings&page=accounts");
  await page.locator("[data-account-row]").filter({ hasText: "Personal" }).first().click();
  const sheet = sheetOf(page);
  const offer = sheet.locator("[data-dav-pair-offer='5']");
  await expect(offer).toContainText("cal.home.example.test has the same address");
  await expect(offer).toContainText(
    "Added separately as minh@home.example.test. Pair it to show its calendars and contacts under Personal and send invitations through Personal.",
  );
  await expect(sheet.getByText("Its password stays as it is. You can unpair it later in its own details.")).toBeVisible();
  await expect(sheet.locator("[data-find-dav]")).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: /Don't suggest/ })).toHaveCount(0);
  await shoot(page, "settings-acct-sheet-general-dav-offer");
  await offer.getByRole("button", { name: "Pair" }).click();
  await expect.poll(() => argsOf(page, "setDavPairing")).toEqual([[5, 2, false]]);
  await expect(sheet.locator("[data-dav-paired-account='5']")).toBeVisible();
  // Work, with another address, offers nothing.
  await page.keyboard.press("Escape");
  await page.locator("[data-account-row]").filter({ hasText: "Work" }).first().click();
  await expect(sheetOf(page).locator("[data-dav-pair-offer]")).toHaveCount(0);
});

async function addByUrl(page: Page) {
  await pinClock(page);
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByRole("radio", { name: /Calendars and contacts/ }).click();
  await page.getByRole("button", { name: "Enter a server URL…" }).click();
  await page.locator("[data-dav-url]").fill("https://cal.home.example.test/");
}

test("Add by server URL shows the new account under the mail account of the user name, password box cleared", async ({ page }) => {
  await setup(page);
  await addByUrl(page);
  const under = page.locator("[data-dav-show-under]");
  await expect(under).toHaveValue("");
  await page.locator("[data-dav-username]").fill("minh@home.example");
  await expect(under).toHaveValue("");
  await page.locator("[data-dav-username]").pressSequentially(".test");
  await expect(under).toHaveValue("2");
  await expect(page.locator("[data-dav-show-under-hint]")).toHaveText(
    "Same address as Personal. Its calendars and contacts appear under Personal, and invitations are sent through it.",
  );
  await shoot(page, "settings-add-account-dav-manual-pair");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.locator("[data-dav-paired='2']")).toBeVisible();
  const same = page.getByRole("checkbox", { name: "Use the same password as Personal" });
  await expect(same).not.toBeChecked();
  await page.locator("[data-dav-password]").fill("synthetic");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect.poll(() => argsOf(page, "addDavAccount")).toHaveLength(1);
  const [[request]] = (await argsOf(page, "addDavAccount")) as [[{ pairedWith?: number | null; samePassword?: boolean; password?: string }]];
  expect(request.pairedWith).toBe(2);
  expect(request.samePassword).toBe(false);
  expect(request.password).toBe("synthetic");
});

test("a choice the user made under Show under survives further typing, and another address names the sender", async ({ page }) => {
  await setup(page);
  await addByUrl(page);
  await page.locator("[data-dav-username]").fill("minh");
  const under = page.locator("[data-dav-show-under]");
  await expect(under).toHaveValue("");
  await under.selectOption("1");
  await expect(page.locator("[data-dav-show-under-hint]")).toHaveText(
    "Its calendars and contacts appear under Work. Invitations will be sent from minh.tran@example.test.",
  );
  await page.locator("[data-dav-username]").fill("minh@home.example.test");
  await expect(under).toHaveValue("1");
  await under.selectOption("");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.locator("[data-dav-paired]")).toHaveCount(0);
  await page.locator("[data-dav-password]").fill("synthetic");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect.poll(() => argsOf(page, "addDavAccount")).toHaveLength(1);
  const [[request]] = (await argsOf(page, "addDavAccount")) as [[{ pairedWith?: number | null }]];
  expect(request.pairedWith).toBe(null);
});

test("the address path keeps the same password ticked", async ({ page }) => {
  await setup(page);
  await pinClock(page);
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByRole("radio", { name: /Calendars and contacts/ }).click();
  await page.locator("[data-dav-email]").fill("minh@home.example.test");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("checkbox", { name: "Use the same password as Personal" })).toBeChecked();
});
