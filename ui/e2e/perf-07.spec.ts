/**
 * Card perf-07 (D109), against the stub bridge: the Download speed of an
 * account under Advanced in the Offline mail group of Account details, as
 * the approved screens settings-offline-speed, settings-offline-speed-closed
 * and settings-offline-speed-fast show it. See "Download speed" in
 * docs/02-architecture.md and "Mail sync coverage" in docs/06-design-system.md.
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
  stored: 12480,
  total: 18230,
  complete: false,
  state: "downloading",
  slow: false,
  speed: "standard",
  cutAt: null,
  serverSearch: true,
};

/** Answers `offlineMail` with `value`, keeping the speed the UI last set, as the store would. */
async function answerWith(page: Page, value: unknown) {
  await page.addInitScript((v) => {
    const held = { ...(v as Record<string, unknown>) };
    window.__nomailerStubOverrides = {
      offlineMail: () => held,
      setDownloadSpeed: (_id: unknown, speed: unknown) => {
        held.speed = speed;
      },
    };
  }, value);
}

const speedCalls = (page: Page) =>
  page.evaluate(() =>
    (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === "setDownloadSpeed").map((c) => c.args),
  );

test("Advanced is folded when the sheet opens and shows the three speeds when opened", async ({ page }) => {
  await answerWith(page, offlineMail);
  await page.goto("/?window=settings#accounts");
  await openDetails(page);
  const group = page.getByRole("group", { name: /^Offline mail/ });
  const advanced = group.getByRole("button", { name: "Advanced" });
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  // Standard adds nothing to the folded row.
  await expect(advanced).toHaveText("Advanced");
  await expect(group.getByRole("radiogroup")).toHaveCount(0);

  await advanced.click();
  await expect(advanced).toHaveAttribute("aria-expanded", "true");
  const speeds = group.getByRole("radiogroup", { name: "Download speed" });
  await expect(speeds.getByRole("radio")).toHaveCount(3);
  await expect(speeds.locator(".sp-t > span")).toHaveText(["Fast", "Standard (recommended)", "Slow"]);
  await expect(speeds.locator(".sp-t small")).toHaveText([
    "Downloads without pausing. Some servers may slow down or briefly block the account.",
    "Pauses briefly between downloads. Suits most servers.",
    "One download at a time. For servers with strict limits, or shared by many people.",
  ]);
  await expect(speeds.getByRole("radio", { name: /^Standard/ })).toBeChecked();
  await expect(group.locator("[data-offline-speed-note]")).toHaveText(
    "Recent mail in the Inbox is always downloaded first, as fast as possible, whatever you choose here.",
  );

  // Saved at once, no confirmation.
  await speeds.getByRole("radio", { name: /^Fast/ }).check();
  expect(await speedCalls(page)).toEqual([[1, "fast"]]);
  await expect(speeds.getByRole("radio", { name: /^Fast/ })).toBeChecked();
  // Up and Down move the choice, and each move is saved. A click does not
  // focus a radio in WebKit, as in Safari: a keyboard user tabs to it.
  await speeds.getByRole("radio", { name: /^Fast/ }).focus();
  await page.keyboard.press("ArrowDown");
  await expect(speeds.getByRole("radio", { name: /^Standard/ })).toBeChecked();
  expect(await speedCalls(page)).toEqual([
    [1, "fast"],
    [1, "standard"],
  ]);
});

test("folded with a speed other than Standard, the row names it; the sheet opens folded again", async ({ page }) => {
  await answerWith(page, { ...offlineMail, speed: "fast", state: "slow-down" });
  await page.goto("/?window=settings#accounts");
  const sheet = await openDetails(page);
  const group = page.getByRole("group", { name: /^Offline mail/ });
  const advanced = group.getByRole("button", { name: /^Advanced/ });
  await expect(advanced).toHaveText("AdvancedDownload speed: Fast");
  await expect(group.locator(".sp-sum")).toHaveText("Download speed: Fast");
  // The server asked the app to slow down: the line stays as before.
  await expect(group.locator("[data-offline-status]")).toHaveText(
    "The server asked the app to slow down. Downloading continues later.",
  );
  await advanced.click();
  await expect(group.locator(".sp-sum")).toHaveCount(0);
  await expect(group.getByRole("radio", { name: /^Fast/ })).toBeChecked();

  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toBeHidden();
  await openDetails(page);
  await expect(page.getByRole("group", { name: /^Offline mail/ }).getByRole("button", { name: /^Advanced/ })).toHaveAttribute(
    "aria-expanded",
    "false",
  );
});

test("a POP3 account has no download speed", async ({ page }) => {
  await answerWith(page, { ...offlineMail, kind: "downloads" });
  await page.goto("/?window=settings#accounts");
  await openDetails(page);
  const group = page.getByRole("group", { name: /^Offline mail/ });
  await expect(group).toContainText("All mail is kept on this computer");
  await expect(group.getByRole("button", { name: /^Advanced/ })).toHaveCount(0);
});
