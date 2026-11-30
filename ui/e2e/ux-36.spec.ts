/**
 * Card ux-36 (D49, slice 4 of Mail sync coverage), against the stub bridge:
 * the Offline mail group of Settings, Accounts, the status bar's progress,
 * the search coverage hint and the reading pane's not-downloaded notice. See
 * "Mail sync coverage" in docs/02-architecture.md and docs/06-design-system.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { openDetails } from "./helpers";

const MB = 1024 * 1024;
type Recorded = { method: string; args: unknown[] };

const offlineMail = {
  kind: "offline",
  windowMonths: 3,
  cacheMb: 2048,
  bodyBytes: 640 * MB,
  searchBytes: 85 * MB,
  stored: 12340,
  total: 48200,
  complete: false,
  state: "downloading",
  slow: false,
  cutAt: null,
  serverSearch: true,
};

async function answerWith(page: Page, value: unknown) {
  await page.addInitScript((v) => {
    window.__nomailerStubOverrides = { offlineMail: () => v };
  }, value);
}

const policyCalls = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "setBodyPolicy").map((c) => c.args),
  );

test("Settings shows the offline mail of an account and changes the window and the limit", async ({ page }) => {
  await answerWith(page, offlineMail);
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Offline mail");
  const group = page.getByRole("group", { name: /^Offline mail/ });
  await expect(group).toBeVisible();
  await expect(group.getByLabel("Download message contents")).toHaveValue("3");
  await expect(group.getByLabel("Download message contents").locator("option")).toHaveText([
    "Last month",
    "Last 3 months",
    "Last 6 months",
    "Last 12 months",
    "All",
  ]);
  await expect(group).toContainText("Older messages are downloaded when you open them. The message list always shows all mail.");
  await expect(group.getByLabel("Storage limit")).toHaveValue("2048");
  await expect(group.getByLabel("Storage limit").locator("option")).toHaveText(["500 MB", "1 GB", "2 GB", "5 GB", "10 GB", "No limit"]);
  await expect(group.getByRole("progressbar", { name: "Storage used" })).toHaveAttribute("aria-valuenow", "31");
  await expect(group.locator("[data-offline-usage]")).toHaveText("640 MB of 2 GB used");
  await expect(group.locator("[data-offline-index]")).toHaveText("Search index: 85 MB (kept for messages removed to save space)");
  await expect(group.locator("[data-offline-status]")).toHaveText(
    "Message list: 12,340 of 48,200 messages. Downloading in the background.",
  );
  await expect(group.locator("[data-offline-notice]")).toHaveCount(0);

  await group.getByLabel("Download message contents").selectOption("6");
  await group.getByLabel("Storage limit").selectOption("none");
  expect(await policyCalls(page)).toEqual([
    [1, 6, 2048],
    [1, 3, null],
  ]);
});

test("without a limit the bar goes; the storage notice names the date and Raise limit focuses the select", async ({ page }) => {
  await answerWith(page, { ...offlineMail, cacheMb: null, cutAt: Date.UTC(2026, 7, 3, 12) / 1000, state: "low-power" });
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Offline mail");
  const group = page.getByRole("group", { name: /^Offline mail/ });
  await expect(group.locator("[data-offline-usage]")).toHaveText("640 MB used");
  await expect(group.getByRole("progressbar")).toHaveCount(0);
  await expect(group.locator("[data-offline-status]")).toHaveText("Paused while Low Power Mode is on.");
  await expect(group.locator("[data-offline-notice]")).toContainText(
    "Storage limit reached. Messages before 3 August 2026 are downloaded when you open them.",
  );
  await group.getByRole("button", { name: "Raise limit" }).click();
  await expect(group.getByLabel("Storage limit")).toBeFocused();
});

test("a POP3 account shows one line instead of the group", async ({ page }) => {
  await answerWith(page, { ...offlineMail, kind: "downloads" });
  await page.goto("/?window=settings#accounts");
  const sheet = await openDetails(page);
  // A POP3 account has no Offline mail tab; General says it keeps everything.
  await expect(sheet.getByRole("tab", { name: "Offline mail" })).toHaveCount(0);
  await expect(sheet.locator("[data-offline-mail]")).toContainText("Mail from this account is kept on this computer in full.");
  await expect(sheet.getByLabel("Storage limit")).toHaveCount(0);
});

test("the web client has no Offline mail group", async ({ page }) => {
  await answerWith(page, null);
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Server");
  await expect(page.getByRole("button", { name: "Check against published settings" })).toBeVisible();
  await expect(page.locator("[data-offline-mail]")).toHaveCount(0);
});

test("the status bar shows the progress of the message lists and opens Settings", async ({ page }) => {
  await answerWith(page, { ...offlineMail, stored: 64, total: 100 });
  await page.goto("/");
  const bar = page.locator("[data-updating]");
  await expect(bar).toHaveText("Updating message list · 64%");
  // Complete: the usual "Up to date" comes back.
  await page.evaluate(() => {
    window.__nomailerStubOverrides = {
      offlineMail: () => ({
        kind: "offline", windowMonths: 3, cacheMb: 2048, bodyBytes: 0, searchBytes: 0,
        stored: 100, total: 100, complete: true, state: "complete", slow: false, cutAt: null, serverSearch: true,
      }),
    };
    window.__nomailerStub?.emit("onMailCoverage", { accountId: 1, mailboxId: 1, stored: 100, total: 100, done: true });
  });
  await expect(bar).toHaveCount(0);
  await expect(page.getByRole("contentinfo", { name: "Status" })).toContainText("Up to date");
});

test("the search results state what was searched", async ({ page }) => {
  await answerWith(page, { ...offlineMail, complete: true, state: "complete" });
  await page.goto("/");
  const search = page.getByRole("searchbox", { name: "Search mail, calendar and contacts" });
  await search.fill("minutes");
  const hint = page.locator("[data-search-coverage]");
  await expect(hint).toHaveText(
    "Searched all mail. Contents of messages downloaded to this computer (at least the last 3 months) are searched here; the server searches the rest.",
  );
});

test("a list still downloading prefixes the hint with its progress", async ({ page }) => {
  await answerWith(page, { ...offlineMail, serverSearch: false, stored: 64, total: 100 });
  await page.goto("/");
  await page.getByRole("searchbox", { name: "Search mail, calendar and contacts" }).fill("minutes");
  await expect(page.locator("[data-search-coverage]")).toHaveText(
    "The message list is still downloading (64%), so some older messages may be missing. Searched the subject and people of all mail, and the contents of messages downloaded to this computer (at least the last 3 months).",
  );
});

test("a message that is not downloaded says so while the server is out of reach", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      loadMessage: () => {
        throw { kind: "network", message: "The server could not be reached." };
      },
    };
  });
  await page.goto("/");
  await page.locator("button.row").first().click();
  const notice = page.locator("[data-not-downloaded]");
  await expect(notice).toHaveText("This message isn't downloaded. It will be when you're back online.");
  // The header still shows from the summary.
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("only Settings asks for the sums over whole tables", async ({ page }) => {
  await answerWith(page, offlineMail);
  await page.goto("/");
  await expect(page.locator("[data-updating]")).toBeVisible();
  const asked = (p: Page) =>
    p.evaluate(() => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "offlineMail").map((c) => c.args[1] ?? false));
  expect((await asked(page)).every((d) => d === false)).toBe(true);
  await page.goto("/?window=settings#accounts");
  await openDetails(page, undefined, "Offline mail");
  await expect(page.locator("[data-offline-usage]")).toBeVisible();
  expect((await asked(page)).every((d) => d === true)).toBe(true);
});
