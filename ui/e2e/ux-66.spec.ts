/**
 * Card ux-66: four screens of the design reference. Sync after New message
 * in every module (`mail-main`, `mail-syncing`), the version at the right
 * of the title bar with an update button (`mail-update`), and the message
 * list heading in two lines (`mail-list-head-long`).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

const ACCOUNTS = [
  { id: 1, name: "Work", username: "minh.tran@example.test", isDefault: true, colour: 1, calendar: true, contacts: true },
  { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
];

/** Two accounts whose sync waits until the test calls `window.__release()`. */
async function slowSync(page: Page) {
  await page.addInitScript((accounts) => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      listAccounts: () => accounts,
      syncAccount: () =>
        new Promise((resolve) => {
          const w = window as unknown as { __release: () => void };
          w.__release = () => resolve({ full: false, stored: 3, removed: 0 });
        }),
    };
  }, ACCOUNTS);
}

const toolbar = (page: Page, name: string) => page.getByRole("toolbar", { name });

async function simplified(page: Page) {
  await page.evaluate(() => (document.documentElement.dataset.commandBar = "simplified"));
}

for (const layout of ["ribbon", "simplified"] as const) {
  test(`Sync follows New message in every module, an ordinary button like Delete (${layout})`, async ({ page }) => {
    await page.goto("/");
    await expect(page.locator("button.row").first()).toBeVisible();
    if (layout === "simplified") await simplified(page);
    const modules = [
      ["Mail commands", "New message", "Delete"],
      ["Calendar commands", "New event", "Day"],
      ["Contact commands", "New contact", null],
    ] as const;
    for (const [i, [bar, primary]] of modules.entries()) {
      if (i === 1) await page.getByRole("button", { name: "Calendar" }).first().click();
      if (i === 2) await page.getByRole("button", { name: "Contacts" }).first().click();
      const buttons = toolbar(page, bar).getByRole("button");
      await expect(buttons.nth(0)).toContainText(primary);
      // The primary button's split arrow (card ux-120) comes before Sync.
      await expect(buttons.nth(1)).toHaveAccessibleName("More new items");
      await expect(buttons.nth(2)).toHaveText("Sync");
      // New message stays the only emphasised button: Sync has the quiet command style of the others.
      await expect(buttons.nth(2)).toHaveClass(/quiet/);
      await expect(buttons.nth(2)).not.toHaveClass(/primary/);
      await expect(buttons.nth(0)).toHaveClass(/primary/);
      await expect(buttons.nth(2)).toHaveAttribute("title", /^Sync \(F9\)/);
      const sync = await buttons.nth(2).boundingBox();
      const next = await buttons.nth(3).boundingBox();
      expect(sync?.height).toBe(next?.height);
    }
    // The old Sync in the title bar is gone.
    await expect(page.locator(".titlebar").getByRole("button", { name: "Sync" })).toHaveCount(0);
  });
}

test("Sync syncs every own account and shows Syncing… until it is done", async ({ page }) => {
  await slowSync(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  const sync = toolbar(page, "Mail commands").getByRole("button", { name: "Sync" });
  await sync.click();
  const busy = toolbar(page, "Mail commands").getByRole("button", { name: "Syncing…" });
  await expect(busy).toHaveAttribute("aria-pressed", "true");
  await expect(busy).toHaveAttribute("title", "Syncing every account… Press Esc to stop");
  await expect(page.locator("footer.status")).toContainText("Syncing · Work 1 of 2 accounts");
  // Pressing it again does nothing.
  await busy.click();
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  await expect(page.locator("footer.status")).toContainText("Syncing · Personal 2 of 2 accounts · 3 new");
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  await expect(toolbar(page, "Mail commands").getByRole("button", { name: "Sync" })).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator("footer.status")).toContainText("Up to date");
  expect((await argsOf(page, "syncAccount")).map((a) => a[0])).toEqual([1, 2]);
});

test("Esc stops a sync before the next account", async ({ page }) => {
  await slowSync(page);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await toolbar(page, "Mail commands").getByRole("button", { name: "Sync" }).click();
  await expect(page.locator("footer.status")).toContainText("Work 1 of 2");
  await page.keyboard.press("Escape");
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  await expect(toolbar(page, "Mail commands").getByRole("button", { name: "Sync" })).toHaveAttribute("aria-pressed", "false");
  expect((await argsOf(page, "syncAccount")).map((a) => a[0])).toEqual([1]);
});

test("Sync in Calendar runs the same sync", async ({ page }) => {
  await slowSync(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await toolbar(page, "Calendar commands").getByRole("button", { name: "Sync" }).click();
  await expect(toolbar(page, "Calendar commands").getByRole("button", { name: "Syncing…" })).toBeVisible();
  await expect(page.locator("footer.status")).toContainText("Syncing · Work 1 of 2 accounts");
});

async function withUpdate(page: Page, offer: unknown) {
  await page.addInitScript((o) => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      getUpdateState: { version: "0.1.4", channel: "stable", channels: ["stable"], configured: true },
      checkForUpdate: o,
    };
  }, offer);
}

test("the version sits at the right of the title bar and opens Settings > About", async ({ page }) => {
  await withUpdate(page, null);
  await page.goto("/");
  const version = page.locator(".titlebar .title-actions").getByRole("button", { name: "v0.1.4" });
  await expect(version).toBeVisible();
  await expect(version).toHaveAttribute("title", "NoMailer 0.1.4 · About NoMailer");
  await expect(page.locator(".titlebar").getByRole("button", { name: /^Update to/ })).toHaveCount(0);
  await expect(page.locator(".titlebar .me")).toHaveCount(0);
  await version.click();
  await expect.poll(() => argsOf(page, "openSettings")).toEqual([["about"]]);
});

test("a newer version shows Update to X, whose popover installs it", async ({ page }) => {
  await withUpdate(page, { version: "0.1.5", notes: "Sync button next to New message", date: null });
  await page.goto("/");
  const update = page.locator(".titlebar").getByRole("button", { name: "Update to 0.1.5" });
  await expect(update).toBeVisible();
  await expect(page.locator(".titlebar").getByRole("button", { name: "v0.1.4" })).toBeVisible();
  // No popover until it is asked for.
  await expect(page.getByRole("dialog", { name: "Update available" })).toHaveCount(0);
  await update.click();
  const pop = page.getByRole("dialog", { name: "Update available" });
  await expect(pop).toContainText("NoMailer 0.1.5 is available");
  await expect(pop).toContainText("You have 0.1.4");
  await expect(pop).toContainText("Sync button next to New message");
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  await update.click();
  await pop.getByRole("button", { name: "Install and restart" }).click();
  await expect.poll(() => argsOf(page, "installUpdate")).toHaveLength(1);
  await expect(page.locator(".titlebar").getByText("Updating…")).toBeVisible();
});

test("Later hides the update button", async ({ page }) => {
  await withUpdate(page, { version: "0.1.5", notes: null, date: null });
  await page.goto("/");
  await page.locator(".titlebar").getByRole("button", { name: "Update to 0.1.5" }).click();
  await page.getByRole("dialog", { name: "Update available" }).getByRole("button", { name: "Later" }).click();
  await expect(page.locator(".titlebar").getByRole("button", { name: /^Update to/ })).toHaveCount(0);
});

test("a build that cannot update itself shows the version only", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      getUpdateState: { version: "0.1.4", channel: "stable", channels: ["stable"], configured: false },
    };
  });
  await page.goto("/");
  await expect(page.locator(".titlebar").getByRole("button", { name: "v0.1.4" })).toBeVisible();
  await expect(page.locator(".titlebar").getByRole("button", { name: /^Update to/ })).toHaveCount(0);
  expect(await argsOf(page, "checkForUpdate")).toHaveLength(0);
});

const LONG = "Harbor Supplies Vietnam · Procurement and Logistics Shared Mailbox";

for (const density of ["compact", "comfortable"] as const) {
  test(`the list heading has the folder in full over a cut account line; Filter and Sort match (${density})`, async ({ page }) => {
    await page.addInitScript((name) => {
      window.__nomailerStubOverrides = {
        ...window.__nomailerStubOverrides,
        listAccounts: [{ id: 1, name, username: "shop@example.test", isDefault: true, colour: 1 }],
      };
    }, LONG);
    await page.goto("/");
    await expect(page.locator("button.row").first()).toBeVisible();
    await page.evaluate((d) => (document.documentElement.dataset.density = d), density);
    const head = page.locator(".list-head");
    const title = head.locator("h1");
    const sub = head.locator(".list-account");
    await expect(title).toHaveText("Inbox");
    await expect(sub).toHaveText(LONG);
    await expect(sub).toHaveAttribute("title", LONG);
    const fit = await page.evaluate(() => {
      const h = document.querySelector(".list-head h1") as HTMLElement;
      const a = document.querySelector(".list-head .list-account") as HTMLElement;
      return { titleCut: h.scrollWidth > h.clientWidth, subCut: a.scrollWidth > a.clientWidth, subSmaller: parseFloat(getComputedStyle(a).fontSize) < parseFloat(getComputedStyle(h).fontSize) };
    });
    expect(fit.titleCut).toBe(false);
    expect(fit.subCut).toBe(true);
    expect(fit.subSmaller).toBe(true);
    // Line 2 is below line 1.
    const t = await title.boundingBox();
    const s = await sub.boundingBox();
    expect(s!.y).toBeGreaterThanOrEqual(t!.y + t!.height - 2);
    const filter = await head.getByRole("button", { name: /Filter|Unread|Flagged|All/ }).first().boundingBox();
    const sort = await head.getByRole("button", { name: /^By / }).boundingBox();
    // The cut account line ends before Filter instead of running under it.
    expect(s!.x + s!.width).toBeLessThanOrEqual(filter!.x);
    expect(filter!.height).toBe(sort!.height);
    expect(filter!.height).toBe(density === "compact" ? 28 : 30);
    // Both are centred on the two-line group.
    const lt = await head.locator(".lt").boundingBox();
    const mid = lt!.y + lt!.height / 2;
    expect(Math.abs(filter!.y + filter!.height / 2 - mid)).toBeLessThanOrEqual(1);
    expect(Math.abs(sort!.y + sort!.height / 2 - mid)).toBeLessThanOrEqual(1);
  });
}

test("a long folder name is cut before Filter and shown in full on hover", async ({ page }) => {
  const FOLDER = "Procurement and Logistics Archive 2026";
  await page.addInitScript((name) => {
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      listMailboxes: [{ id: 1, name, role: null, parentId: null, total: 3, unread: 0, listComplete: true }],
    };
  }, FOLDER);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  const head = page.locator(".list-head");
  const title = head.locator("h1");
  await expect(title).toHaveText(FOLDER);
  await expect(title).toHaveAttribute("title", FOLDER);
  expect(await title.evaluate((h) => h.scrollWidth > h.clientWidth)).toBe(true);
  const t = await title.boundingBox();
  const filter = await head.getByRole("button", { name: /Filter|Unread|Flagged|All/ }).first().boundingBox();
  expect(t!.x + t!.width).toBeLessThanOrEqual(filter!.x);
});

for (const layout of ["ribbon", "simplified"] as const) {
  test(`Sync has no background while syncing and on hover (${layout})`, async ({ page }) => {
    await slowSync(page);
    await page.goto("/");
    await expect(page.locator("button.row").first()).toBeVisible();
    if (layout === "simplified") await simplified(page);
    const bar = toolbar(page, "Mail commands");
    const clear = (c: string) => c === "rgba(0, 0, 0, 0)" || c === "transparent";
    const bg = (b: ReturnType<typeof bar.getByRole>) => b.evaluate((e) => getComputedStyle(e).backgroundColor);
    const idle = bar.getByRole("button", { name: "Sync" });
    await idle.hover();
    expect(clear(await bg(idle))).toBe(true);
    await idle.click();
    const busy = bar.getByRole("button", { name: "Syncing…" });
    await expect(busy).toHaveAttribute("aria-pressed", "true");
    expect(clear(await bg(busy))).toBe(true);
    await busy.hover();
    expect(clear(await bg(busy))).toBe(true);
    await page.mouse.move(600, 400);
    expect(clear(await bg(busy))).toBe(true);
    await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
    await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  });
}
