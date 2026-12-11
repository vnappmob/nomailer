/**
 * Card ux-38, slice 1 (D50): the rail always shows Mail, Calendar and
 * Contacts, the Mail badge counts every own Inbox, one icon per own account
 * sits under the modules, and Calendar and Contacts group every account's
 * calendars and address books ("Multiple accounts in one window" in
 * docs/02-architecture.md). The stub has Work (JMAP, with a linked Team
 * Mailbox), Personal (no calendars or contacts) and Harbor Shop (calendars
 * offered, none there).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";
import { calls, dragWithMouse } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function severalAccounts(page: Page, options: { noCalendars?: boolean } = {}) {
  await page.addInitScript((noCalendars) => {
    const HOUR = 3600_000;
    const today = new Date(new Date().setHours(0, 0, 0, 0)).getTime();
    const folder = (id: number, name: string, role: string | null, unread = 0) => ({
      id,
      name,
      role,
      parentId: null,
      total: unread,
      unread,
      listComplete: true,
    });
    const cal = (id: number, name: string) => ({
      id,
      name,
      isDefault: true,
      isVisible: true,
      mayWrite: true,
      mayDelete: true,
      color: null,
      colorPending: false,
      canSchedule: true,
    });
    const occ = (eventId: number, title: string, calendarId: number, hour: number) => ({
      eventId,
      recurrenceId: null,
      start: today + hour * HOUR,
      end: today + (hour + 1) * HOUR,
      allDay: false,
      title,
      location: "",
      calendarIds: [calendarId],
      recurring: false,
      myStatus: null,
      status: null,
      pending: false,
    });
    const book = (id: number, name: string) => ({ id, name, isDefault: true, mayWrite: true, contacts: 0, groups: [] });
    const offers = !noCalendars;
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: offers, contacts: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false, calendar: false, contacts: false },
        { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test" },
        { id: 4, name: "Harbor Shop", username: "shop@example.test", isDefault: false, calendar: offers, contacts: false },
      ],
      listMailboxes: (accountId: unknown) =>
        ({
          1: [folder(1, "Inbox", "inbox", 5), folder(6, "Projects", null)],
          2: [folder(21, "Inbox", "inbox", 4), folder(22, "Sent", "sent")],
          3: [folder(31, "Inbox", "inbox", 7)],
          4: [folder(41, "Inbox", "inbox", 3)],
        })[accountId as number] ?? [],
      "calendar.listCalendars": (accountId: unknown) =>
        offers ? (({ 1: [cal(1, "Calendar")], 3: [cal(301, "Team calendar")] })[accountId as number] ?? []) : [],
      "calendar.listOccurrences": (accountId: unknown) =>
        offers
          ? (({ 1: [occ(21, "Work stand-up", 1, 9)], 3: [occ(321, "Team board prep", 301, 11)] })[accountId as number] ?? [])
          : [],
      listAddressBooks: (accountId: unknown) => ({ 1: [book(1, "Contacts")], 3: [book(301, "Team contacts")] })[accountId as number] ?? [],
      directoryList: { state: "none", entries: [] },
      listContacts: [],
    };
  }, options.noCalendars ?? false);
}

const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });
const accountIcons = (page: Page) => rail(page).getByRole("group", { name: "Accounts" }).getByRole("button");

async function openCalendar(page: Page) {
  await rail(page).getByRole("button", { name: "Calendar" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.listOccurrences");
}

test("with one account the rail has the three modules and no account icons", async ({ page }) => {
  await page.goto("/");
  await expect(rail(page).getByRole("button", { name: /Mail$/ })).toBeVisible();
  await expect(rail(page).getByRole("button", { name: "Calendar" })).toBeVisible();
  await expect(rail(page).getByRole("button", { name: "Contacts" })).toBeVisible();
  await expect(rail(page).getByRole("group", { name: "Accounts" })).toHaveCount(0);
});

test("the rail shows every module, the All Inboxes badge and one icon per own account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  // Personal offers neither calendars nor contacts; both modules stay.
  await rail(page).getByRole("button", { name: "Personal · minh@home.example.test, 4 unread" }).click();
  await expect(rail(page).getByRole("button", { name: "Calendar" })).toBeVisible();
  await expect(rail(page).getByRole("button", { name: "Contacts" })).toBeVisible();
  // 5 + 4 + 3: the linked Team Mailbox is not counted.
  await expect(rail(page).getByRole("button", { name: /Mail$/ })).toContainText("12");
  await expect(accountIcons(page)).toHaveText(["W5", "P4", "HS3"]);
  await expect(accountIcons(page).nth(0)).toHaveAttribute("title", "Work · minh@example.test");
});

test("in Mail an account icon opens that account's Inbox", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect.poll(async () => (await argsOf(page, "listMailboxes")).map((a) => a[0])).toContain(4);
  await accountIcons(page).nth(1).click();
  const listed = async () => [...(await argsOf(page, "listEmails")), ...(await argsOf(page, "listConversations"))].map((a) => a[0]);
  await expect.poll(listed).toContain(21);
  await expect(accountIcons(page).nth(1)).toHaveClass(/current/);
});

test("Calendar groups calendars by account on one grid", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await openCalendar(page);
  const side = page.getByRole("complementary", { name: "Calendars" });
  await expect(side.getByRole("button", { name: /^Work/ })).toBeVisible();
  await expect(side.getByRole("button", { name: /^Team Mailbox/ })).toBeVisible();
  // Card ux-113: no sentence in the list; the info button at the foot names them.
  await expect(side.getByText(/have no calendars/)).toHaveCount(0);
  await side.getByRole("button", { name: "About calendars: 2 accounts have none" }).click();
  const info = page.getByRole("dialog", { name: "About calendars" });
  await expect(info).toContainText("Personal has no calendars on its server.");
  await expect(info).toContainText("Harbor Shop has no calendars on its server.");
  await page.keyboard.press("Escape");
  const grid = page.getByRole("region", { name: "Calendar" });
  await expect(grid.getByText("Work stand-up")).toBeVisible();
  await expect(grid.getByText("Team board prep")).toBeVisible();
  // Since D53 an account icon opens Mail filtered on the account (ux-47.spec.ts).
  // A group collapses on its header.
  await side.getByRole("button", { name: /^Team Mailbox/ }).click();
  await expect(side.getByText("Team calendar")).toHaveCount(0);
  await expect(grid.getByText("Team board prep")).toBeVisible();
});

test("a new event can go to a calendar of another account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await openCalendar(page);
  await page.getByRole("button", { name: /New event/ }).first().click();
  const dialog = page.getByRole("dialog", { name: "New event" });
  await dialog.getByRole("textbox", { name: /Title/ }).fill("Synthetic event");
  const box = dialog.getByRole("button", { name: /^Calendar: / });
  await expect(box).toHaveText(/Calendar\s*·\s*Work/);
  await box.click();
  await page.getByRole("listbox").getByRole("option", { name: "Team calendar" }).click();
  await dialog.getByRole("button", { name: /^Save/ }).click();
  await expect.poll(() => calls(page)).toContain("calendar.createEvent");
  const [create] = await argsOf(page, "calendar.createEvent");
  expect(create?.slice(0, 2)).toEqual([3, 301]);
});

test("Calendar says why when no account offers calendars", async ({ page }) => {
  await severalAccounts(page, { noCalendars: true });
  await page.goto("/");
  await rail(page).getByRole("button", { name: "Calendar" }).click();
  await expect(page.getByRole("heading", { name: "No calendars yet" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Add an account…" })).toBeVisible();
  await expect(page.getByRole("button", { name: /New event/ }).first()).toBeDisabled();
  await expect(page.getByRole("button", { name: "Today" })).toBeDisabled();
});

test("an icon's context menu marks the account's Inbox read after asking", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await accountIcons(page).nth(2).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark all as read" }).click();
  await expect(page.getByRole("dialog")).toContainText("all 3 unread messages in the Inbox of Harbor Shop");
  await page.getByRole("dialog").getByRole("button", { name: "Mark as read" }).click();
  await expect.poll(async () => (await argsOf(page, "markMailboxRead")).map((a) => a[0])).toEqual([41]);
});

test("Shift+F10 on a focused icon opens its menu", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await accountIcons(page).nth(0).focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Account settings…" })).toBeVisible();
});

test("Contacts groups address books by account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await rail(page).getByRole("button", { name: "Contacts" }).click();
  const books = page.getByRole("navigation", { name: "Address books" });
  await expect(books.getByText("Team contacts")).toBeVisible();
  await expect(books.getByText(/have no address books/)).toHaveCount(0);
  await books.getByRole("button", { name: "About address books: 2 accounts have none" }).click();
  await expect(page.getByRole("dialog", { name: "About address books" })).toContainText("Harbor Shop has no address books on its server.");
  await page.keyboard.press("Escape");
  await expect(books.locator(".account.coloured")).toHaveCount(2);
});

test("dragging an icon reorders the accounts, stored as a local preference", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  const work = accountIcons(page).nth(0);
  // Onto the upper half of Work: Harbor Shop goes first.
  await dragWithMouse(page, accountIcons(page).nth(2), work, 4);
  await expect.poll(async () => (await argsOf(page, "setAccountOrder")).map((a) => a[0])).toEqual([[4, 1, 2]]);
});

test("a timed event stays inside its day's column", async ({ page }) => {
  // WebKit kept the first day column as wide as the whole week on the first
  // layout, so its events covered every day (found in review of slice 1).
  // The week view is chosen before the page loads: switching views lays the
  // grid out again and hid the fault.
  await page.addInitScript(() => localStorage.setItem("calendarView", "week"));
  await page.goto("/");
  await openCalendar(page);
  const event = page.locator(".event.timed").first();
  await expect(event).toBeVisible();
  const boxes = await page.evaluate(() => {
    const ev = document.querySelector(".event.timed") as HTMLElement;
    const column = ev.parentElement as HTMLElement;
    const columns = [...(column.parentElement as HTMLElement).children] as HTMLElement[];
    const r = (el: HTMLElement) => el.getBoundingClientRect();
    return { ev: [r(ev).left, r(ev).right], col: [r(column).left, r(column).right], widths: columns.map((c) => Math.round(r(c).width)) };
  });
  // Every day column is the same width, and the event is inside its own.
  expect(new Set(boxes.widths).size).toBe(1);
  expect(boxes.ev[0]).toBeGreaterThanOrEqual(boxes.col[0]);
  expect(boxes.ev[1]).toBeLessThanOrEqual(boxes.col[1]);
});

// ---- Slice 2: every account in the folder pane (D50) ------------------------

const pane = (page: Page) => page.locator("#pane-folders");
const header = (page: Page, id: number) => pane(page).locator(`[data-account="${id}"]`);
/** The chevron of an account header: the only part that collapses it (card ux-124). */
const twisty = (page: Page, id: number) => pane(page).locator(`[data-account-twisty="${id}"]`);
const folderButton = (page: Page, id: number) => pane(page).locator(`[data-folder="${id}"]`);
const listed = async (page: Page) =>
  [...(await argsOf(page, "listEmails")), ...(await argsOf(page, "listConversations"))].map((a) => a[0]);

test("the folder pane shows every account at once; a linked account starts collapsed with its Inbox count", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect(pane(page).locator("[data-account]")).toHaveCount(4);
  const order = await pane(page).locator("[data-account]").evaluateAll((els) => els.map((e) => e.getAttribute("data-account")));
  expect(order).toEqual(["1", "3", "2", "4"]);
  for (const id of [1, 2, 4]) await expect(header(page, id)).toHaveAttribute("aria-expanded", "true");
  await expect(header(page, 3)).toHaveAttribute("aria-expanded", "false");
  await expect(header(page, 3).locator(".count")).toHaveText("7");
  await expect(header(page, 1).locator(".count")).toHaveCount(0);
  for (const id of [1, 6, 21, 22, 41]) await expect(folderButton(page, id)).toBeVisible();
  await expect(folderButton(page, 31)).toHaveCount(0);
  // Each header carries its account's colour with several accounts.
  await expect(header(page, 2)).toHaveClass(/coloured/);
});

test("a header's chevron collapses its section without opening the account, and the pane remembers it", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect(folderButton(page, 21)).toBeVisible();
  await twisty(page, 2).click();
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "false");
  await expect(folderButton(page, 21)).toHaveCount(0);
  await expect(header(page, 2).locator(".count")).toHaveText("4");
  expect(await listed(page)).not.toContain(21);
  await page.reload();
  await expect(header(page, 1)).toHaveAttribute("aria-expanded", "true");
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "false");
  // The keyboard: Right expands, Left collapses.
  await header(page, 2).focus();
  await page.keyboard.press("ArrowRight");
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowLeft");
  await expect(header(page, 2)).toHaveAttribute("aria-expanded", "false");
});

test("a folder of another account makes the window act on that account", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await expect(folderButton(page, 1)).toHaveClass(/active/);
  await folderButton(page, 21).click();
  await expect.poll(() => listed(page)).toContain(21);
  await expect(folderButton(page, 21)).toHaveClass(/active/);
  // Every account stays in the pane.
  await expect(folderButton(page, 1)).toBeVisible();
  await expect(page.locator(".list-account")).toHaveText("Personal");
  // No account is chosen on the rail: Mail still shows every account (D53).
  await expect(accountIcons(page).nth(1)).not.toHaveClass(/current/);
  await expect.poll(async () => (await argsOf(page, "accountQuota")).map((a) => a[0])).toContain(2);
  await expect.poll(async () => (await argsOf(page, "getRules")).map((a) => a[0])).toContain(2);
  await page.getByRole("button", { name: "Rules", exact: true }).click();
  await expect.poll(async () => (await argsOf(page, "openSettings")).map((a) => a[0])).toContain("rules-2");
  await page.getByRole("button", { name: "Automatic replies" }).first().click();
  await expect.poll(async () => (await argsOf(page, "openSettings")).map((a) => a[0])).toContain("auto-replies-2");
});

test("another account's folder lists that folder's own messages, not the previous account's", async ({ page }) => {
  await severalAccounts(page);
  await page.addInitScript(() => {
    const now = Math.floor(Date.now() / 1000);
    const row = (id: number, subject: string) => ({
      id,
      subject,
      from: [{ name: "Robin Example", email: "robin@example.test" }],
      receivedAt: now - 3600,
      unread: true,
      flagged: false,
      preview: "Synthetic.",
    });
    const rows = (m: unknown) =>
      (({ 1: [row(101, "Work planning")], 21: [row(2101, "Your statement is ready")] }) as Record<number, unknown[]>)[m as number] ?? [];
    Object.assign(window.__nomailerStubOverrides ?? {}, {
      listEmails: (m: unknown, offset: unknown) => (offset === 0 ? rows(m) : []),
      listConversations: (m: unknown, offset: unknown) =>
        offset === 0 ? (rows(m) as object[]).map((r) => ({ ...r, count: 1, unreadCount: 1 })) : [],
    });
  });
  await page.goto("/");
  const list = page.locator("#pane-list");
  await expect(list).toContainText("Work planning");
  await folderButton(page, 21).click();
  await expect(list).toContainText("Your statement is ready");
  await expect(list).not.toContainText("Work planning");
  // And back: the first account's folder lists its own messages again.
  await folderButton(page, 1).click();
  await expect(list).toContainText("Work planning");
  await expect(list).not.toContainText("Your statement is ready");
});

test("in Mail an account icon expands a collapsed section and selects its Inbox", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await twisty(page, 4).click();
  await expect(folderButton(page, 41)).toHaveCount(0);
  await accountIcons(page).nth(2).click();
  await expect(header(page, 4)).toHaveAttribute("aria-expanded", "true");
  await expect(folderButton(page, 41)).toHaveClass(/active/);
  await expect.poll(() => listed(page)).toContain(41);
});

test("Collapse other accounts in an icon's menu leaves only that account open", async ({ page }) => {
  await severalAccounts(page);
  await page.goto("/");
  await accountIcons(page).nth(0).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Collapse other accounts" }).click();
  await expect(header(page, 1)).toHaveAttribute("aria-expanded", "true");
  for (const id of [2, 3, 4]) await expect(header(page, id)).toHaveAttribute("aria-expanded", "false");
});

test("the Outbox and the changes not saved list every account, each acted on in its own account", async ({ page }) => {
  await severalAccounts(page);
  await page.addInitScript(() => {
    const item = (draftId: number, subject: string, failed: boolean) => ({
      draftId,
      subject,
      to: [{ name: null, email: "robin@example.test" }],
      sending: true,
      failed,
      attempts: failed ? 1 : 0,
      error: failed ? "Refused." : null,
      errorKind: failed ? "server" : null,
      sendAt: null,
      held: false,
    });
    Object.assign(window.__nomailerStubOverrides ?? {}, {
      listOutbox: (accountId: unknown) =>
        ({ 1: [item(501, "Quarterly report", false)], 4: [item(504, "Order 4417", true)] })[accountId as number] ?? [],
      listFailedChanges: (accountId: unknown) =>
        accountId === 2 ? [{ operationId: 77, action: "Move", subject: "Receipts", error: "refused", errorKind: "server" }] : [],
    });
  });
  await page.goto("/");
  const outbox = pane(page).getByRole("region", { name: "Outbox" });
  await expect(outbox.locator("li")).toHaveCount(2);
  await expect(outbox.locator("li").nth(0).locator(".account")).toHaveText("Work");
  await expect(outbox.locator("li").nth(1).locator(".account")).toHaveText("Harbor Shop");
  const notice = page.locator("#unsaved-changes");
  await expect(notice).toContainText("Personal: Move: “Receipts”.");
  await expect(notice).toContainText("Harbor Shop: “Order 4417” was not sent.");
  await expect(page.locator("footer.status")).toContainText("2 changes not saved");
  await notice.getByRole("button", { name: "Retry" }).first().click();
  await expect.poll(() => argsOf(page, "retryChange")).toContainEqual([2, 77]);
});

test("with one account the pane looks as before: one section, no colour, no account names in the Outbox", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listOutbox: [{ draftId: 9, subject: "Budget", to: [], sending: true, failed: false, attempts: 0, error: null, errorKind: null, sendAt: null, held: false }],
    };
  });
  await page.goto("/");
  await expect(pane(page).locator("[data-account]")).toHaveCount(1);
  const only = pane(page).locator("[data-account]");
  await expect(only).toHaveAttribute("aria-expanded", "true");
  await expect(only).not.toHaveClass(/coloured/);
  await expect(pane(page).getByRole("region", { name: "Outbox" }).locator(".account")).toHaveCount(0);
  // The header can still collapse, from its chevron (card ux-124).
  await pane(page).locator("[data-account-twisty]").click();
  await expect(only).toHaveAttribute("aria-expanded", "false");
});
