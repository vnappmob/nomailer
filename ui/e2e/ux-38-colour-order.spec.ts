/**
 * Card ux-38, slice 3 (D50): the account colour is chosen from the account
 * header's context menu and in Settings, Accounts; the order is changed by
 * dragging a header, with Move up and Move down, and in Settings (the
 * colour dot's popover; the drag handle, with Alt+Up and Alt+Down on it, and
 * Alt+Up and Alt+Down on the row's name since card ux-65). Both are
 * local preferences of the device ("Slice 3 as built" in
 * docs/02-architecture.md). The stub keeps the accounts in memory, so a
 * change reads back as the shell would answer.
 */
import { expect, test, type Page } from "@playwright/test";
import { dragWithMouse, openDetails, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function accountsWithState(page: Page) {
  await page.addInitScript(() => {
    type A = { id: number; name: string; username: string; isDefault: boolean; colour: number; parentId?: number; ownerEmail?: string };
    const list: A[] = [
      { id: 1, name: "Work", username: "minh@example.test", isDefault: true, colour: 1 },
      { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, colour: 2 },
      { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, colour: 3, parentId: 1, ownerEmail: "team@example.test" },
      { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, colour: 4 },
    ];
    const folder = (id: number, name: string, role: string | null, unread = 0) => ({
      id,
      name,
      role,
      parentId: null,
      total: unread,
      unread,
      listComplete: true,
    });
    window.__nomailerStubOverrides = {
      listAccounts: () => list,
      setAccountColour: (id: unknown, colour: unknown) => {
        const a = list.find((x) => x.id === id);
        if (a) a.colour = colour as number;
      },
      setAccountOrder: (ids: unknown) => {
        const order = ids as number[];
        // Own accounts in the given order, each followed by its linked ones.
        const own = order.map((id) => list.find((x) => x.id === id)).filter((x): x is A => !!x);
        const next: A[] = [];
        for (const a of own) next.push(a, ...list.filter((l) => l.parentId === a.id));
        list.splice(0, list.length, ...next);
      },
      listMailboxes: (accountId: unknown) =>
        ({
          1: [folder(1, "Inbox", "inbox", 5)],
          2: [folder(21, "Inbox", "inbox", 4)],
          3: [folder(31, "Inbox", "inbox", 7)],
          4: [folder(41, "Inbox", "inbox", 3)],
        })[accountId as number] ?? [],
      "calendar.listCalendars": [],
      "calendar.listOccurrences": [],
      listAddressBooks: [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  });
}

const pane = (page: Page) => page.locator("#pane-folders");
const header = (page: Page, id: number) => pane(page).locator(`[data-account="${id}"]`);
const headerIds = (page: Page) =>
  pane(page).locator("[data-account]").evaluateAll((els) => els.map((e) => Number(e.getAttribute("data-account"))));

test("the header's context menu sets the account's colour as a local preference", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/");
  await expect(header(page, 2)).toHaveAttribute("style", /--cal-2\b/);
  await header(page, 2).click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Account actions" });
  // The eight colours are one Colour › submenu (card ux-112).
  await menu.getByRole("menuitem", { name: /^Colour/ }).click();
  const colours = page.getByRole("menu", { name: "Colour", exact: true });
  await expect(colours.getByRole("menuitemcheckbox", { name: "Indigo" })).toHaveAttribute("aria-checked", "true");
  await colours.getByRole("menuitemcheckbox", { name: "Violet" }).click();
  await expect.poll(async () => argsOf(page, "setAccountColour")).toEqual([[2, 5]]);
  await expect(header(page, 2)).toHaveAttribute("style", /--cal-5\b/);
  // The rail icon follows, and the other accounts keep theirs.
  await expect(header(page, 1)).toHaveAttribute("style", /--cal-1\b/);
  await expect(page.getByRole("navigation", { name: "Modules" }).getByRole("group", { name: "Accounts" }).getByRole("button").nth(1)).toHaveAttribute(
    "style",
    /--cal-5\b/,
  );
});

test("Move up and Move down in the header menu reorder the own accounts", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/");
  expect(await headerIds(page)).toEqual([1, 3, 2, 4]);
  await header(page, 4).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Move up" }).click();
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[1, 4, 2]]);
  expect(await headerIds(page)).toEqual([1, 3, 4, 2]);
  // The first account cannot move up, and a linked account has no Move items.
  await header(page, 1).click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Move up" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await header(page, 3).click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Move up" })).toHaveCount(0);
  await page.getByRole("menuitem", { name: /^Colour/ }).click();
  await expect(page.getByRole("menuitemcheckbox", { name: "Teal" })).toBeVisible();
});

test("Shift+F10 on a focused header opens its menu", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/");
  await header(page, 2).focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Move down" })).toBeVisible();
});

test("dragging a header reorders the accounts; a linked header cannot be dragged", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/");
  await expect(header(page, 3)).not.toHaveAttribute("data-reorder", /.*/);
  const work = header(page, 1);
  await dragWithMouse(page, header(page, 4), work, 3);
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[4, 1, 2]]);
  expect(await headerIds(page)).toEqual([4, 1, 3, 2]);
});

test("Settings, Accounts: the details sheet offers the eight colours, one per account", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/?window=settings&page=accounts");
  const rows = page.locator("[data-account-row]");
  // Own accounts only; the linked one has no row of its own.
  await expect(rows).toHaveCount(3);
  // No arrow buttons any more, and no colour row under each account (the dot replaces it).
  await expect(page.getByRole("button", { name: /^Move .* (up|down)$/ })).toHaveCount(0);
  await expect(page.getByRole("radiogroup")).toHaveCount(0);
  // The avatar has the rail's initials (ux-40).
  await expect(rows.nth(2).locator(".initial")).toHaveText("HS");
  // The colours are in the account's details sheet, one button each (card ux-64).
  const sheet = await openDetails(page, "Personal");
  const colours = sheet.getByRole("group", { name: "Colour of Personal" });
  await expect(colours.getByRole("button")).toHaveCount(8);
  await expect(colours.getByRole("button", { name: "Indigo" })).toHaveAttribute("aria-pressed", "true");
  await colours.getByRole("button", { name: "Blue" }).click();
  await expect.poll(async () => argsOf(page, "setAccountColour")).toEqual([[2, 6]]);
  await expect(colours.getByRole("button", { name: "Blue" })).toHaveAttribute("aria-pressed", "true");
  await expect(sheet).toBeVisible();
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toHaveCount(0);
  await expect(rows.nth(1).locator(".initial")).toHaveAttribute("style", /--cal-6/);
});

test("Settings, Accounts: the handle reorders by drag and with Alt+Up and Alt+Down", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/?window=settings&page=accounts");
  const rows = page.locator("[data-account-row]");
  const order = () => (argsOf(page, "setAccountOrder") as Promise<unknown[][]>).then((a) => a.map((x) => x[0]).at(-1));
  // Keyboard: the focused handle moves its account and keeps the focus.
  const handle = page.getByRole("button", { name: "Reorder Personal" });
  await handle.focus();
  await page.keyboard.press("Alt+ArrowUp");
  await expect.poll(order).toEqual([2, 1, 4]);
  await expect(rows.first()).toHaveAttribute("data-account-row", "2");
  await expect(page.locator("[data-order-note]")).toHaveText("Personal moved to position 1 of 3.");
  await expect(handle).toBeFocused();
  // At the top Alt+Up does nothing; Alt+Down moves it back.
  await page.keyboard.press("Alt+ArrowUp");
  await page.keyboard.press("Alt+ArrowDown");
  await expect.poll(order).toEqual([1, 2, 4]);
  expect((await argsOf(page, "setAccountOrder")).length).toBe(2);
  await expect(page.locator("[data-order-note]")).toHaveText("Personal moved to position 2 of 3.");
  // A plain arrow key is left alone (it is not a move).
  await page.keyboard.press("ArrowDown");
  expect((await argsOf(page, "setAccountOrder")).length).toBe(2);
  // Dragging the handle of the last account above the first.
  const first = rows.first();
  await dragWithMouse(page, rows.nth(2).locator(".grip"), first, 3);
  await expect.poll(order).toEqual([4, 1, 2]);
});

test("Settings, Accounts: Alt+Down on a row moves it; Set as default and Remove are in the account's sheet (card ux-65)", async ({ page }) => {
  await accountsWithState(page);
  await page.goto("/?window=settings&page=accounts");
  await expect(page.getByRole("button", { name: /^More actions for / })).toHaveCount(0);
  const work = page.locator("[data-open-details='1']");
  await work.focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[2, 1, 4]]);
  await expect(page.locator("[data-account-row]").nth(1)).toHaveAttribute("data-account-row", "1");
  await expect(work).toBeFocused();
  // Set as default on another account, in its sheet.
  const sheet = await openDetails(page, "Harbor Shop");
  await sheet.getByRole("button", { name: "Set as default" }).click();
  await expect.poll(async () => argsOf(page, "setDefaultAccount")).toEqual([[4]]);
  // The Remove tab asks nothing and removes nothing until its button is pressed.
  await sheet.getByRole("tab", { name: "Remove" }).click();
  await expect(sheet.getByRole("button", { name: "Remove Harbor Shop" })).toBeVisible();
  await sheet.getByRole("button", { name: "Done" }).click();
  expect(await argsOf(page, "removeAccount")).toEqual([]);
});

test("Settings, Accounts: no sideways scrolling at the window's minimum size; long text ends in an ellipsis", async ({ page }) => {
  await accountsWithState(page);
  await page.addInitScript(() => {
    const o = window.__nomailerStubOverrides as Record<string, unknown>;
    const list = (o.listAccounts as () => { id: number; name: string; username: string }[])();
    const personal = list.find((a) => a.id === 2);
    if (personal) {
      personal.name = "Personal mail with a rather long display name that keeps going well past the width of the row";
      personal.username = "minh.nguyen.personal.address@home.example.test";
    }
  });
  await page.setViewportSize({ width: 760, height: 480 });
  await page.goto("/?window=settings&page=accounts");
  await expect(page.locator("[data-account-row]")).toHaveCount(3);
  const widths = await page.evaluate(() => {
    const pageEl = document.querySelector(".page") as HTMLElement;
    const rows = [...document.querySelectorAll<HTMLElement>("[data-account-row]")];
    return { page: [pageEl.scrollWidth, pageEl.clientWidth], rows: rows.map((r) => [r.scrollWidth, r.clientWidth]) };
  });
  expect(widths.page[0]).toBeLessThanOrEqual(widths.page[1]!);
  for (const [scroll, client] of widths.rows) expect(scroll).toBeLessThanOrEqual(client!);
  // Every control of a row is inside the window.
  const box = await page.locator('[data-account-row="4"] .chev').boundingBox();
  expect(box && box.x + box.width).toBeLessThanOrEqual(760);
  const name = page.locator('[data-account-row="2"] .label .truncate');
  await expect(name).toHaveAttribute("title", "Personal mail with a rather long display name that keeps going well past the width of the row");
  expect(await name.evaluate((e) => e.scrollWidth > e.clientWidth)).toBe(true);
  await expect(page.locator('[data-account-row="2"] .desc.truncate')).toHaveAttribute("title", "minh.nguyen.personal.address@home.example.test");
});

test("with one account there is no colour menu, no colour row and no order controls", async ({ page }) => {
  await page.goto("/");
  await pane(page).locator("[data-account]").first().click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Move up" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: /^Colour/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.goto("/?window=settings&page=accounts");
  await expect(page.getByRole("button", { name: /^Colour of / })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Reorder / })).toHaveCount(0);
  const sheet = await openDetails(page);
  await expect(sheet.getByRole("button", { name: "Set as default" })).toHaveCount(0);
});
