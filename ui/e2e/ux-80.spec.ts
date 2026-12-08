/**
 * Card ux-80: CalDAV and CardDAV accounts without calendars or address books
 * ("CalDAV and CardDAV (card p5-15, D83)", "Empty accounts", in
 * docs/02-architecture.md; approved screens `cal-dav-empty`,
 * `cal-dav-create`, `contacts-dav-empty`, `cal-dav-sync-error` and
 * `settings-add-account-dav-empty`). The stub bridge answers with a
 * synthetic account on `dav.example.test` whose server creates collections,
 * and one on `shop.example.test` whose server does not.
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
  .NOMAILER_UX80_SHOTS;

/** Saves a screenshot in light and dark when `NOMAILER_UX80_SHOTS` names a directory (the card's review). */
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
 * The accounts, with the DAV sync state given, and collections that appear
 * once the UI creates them (`creating` until a test says otherwise).
 */
async function setup(page: Page, opts: { sync?: Record<string, unknown> | null; refused?: boolean; waiting?: boolean } = {}) {
  await pinClock(page);
  await page.addInitScript((o) => {
    const made: { kind: string; name: string; color: string | null; id: number }[] = [];
    const dav = (id: number, user: string, host: string, create: boolean) => ({
      id,
      name: user,
      username: user,
      isDefault: false,
      calendar: true,
      contacts: true,
      mail: false,
      host,
      colour: id === 51 ? 3 : 5,
      canCreateCalendars: create,
      canCreateAddressBooks: create,
      dav: { calendars: `https://${host}/dav/cal/user/`, contacts: `https://${host}/dav/card/user/`, address: user, via: "srv" },
    });
    const book = (id: number, name: string, extra: Record<string, unknown> = {}) => ({
      id,
      name,
      isDefault: id === 1,
      mayWrite: true,
      contacts: 0,
      groups: [],
      ...extra,
    });
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      listAccounts: [
        { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        dav(51, "me@dav.example.test", "dav.example.test", true),
        dav(52, "shop@shop.example.test", "shop.example.test", false),
      ],
      "calendar.listCalendars": (account: number) => {
        if (account === 1) {
          return [{ id: 1, name: "Family", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false }];
        }
        if (account !== 51) return [];
        return made
          .filter((m) => m.kind === "calendar")
          .map((m) => ({
            id: m.id,
            name: m.name,
            isDefault: false,
            isVisible: true,
            mayWrite: true,
            mayDelete: true,
            color: m.color,
            colorPending: false,
            creating: true,
            waiting: o.waiting === true,
          }));
      },
      // The stub's events answer every account alike; one grid of them would repeat each event.
      "calendar.listOccurrences": [],
      listAddressBooks: (account: number) => {
        if (account === 1) return [book(1, "Personal")];
        if (account !== 51) return [];
        return made.filter((m) => m.kind === "contacts").map((m) => book(m.id, m.name, { creating: true, waiting: o.waiting === true }));
      },
      createCollection: (_account: number, kind: string, name: string, color: string | null) => {
        const id = 900 + made.length;
        made.push({ kind, name, color, id });
        return id;
      },
      listRefusedCreates: (account: number) =>
        o.refused && account === 51 ? [{ operationId: 7, kind: "calendar", name: "Calendar", reason: "the server does not allow it" }] : [],
      davSyncStates: o.sync ? [{ accountId: 51, syncing: false, first: true, error: null, ...o.sync }] : [],
    };
  }, opts);
}

async function openCalendar(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await expect.poll(() => calls(page)).toContain("calendar.listCalendars");
}

test("an account whose server creates calendars shows the empty state and creates one", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  const block = page.locator('[data-dav-empty="51"]');
  // Card ux-113: one row; the sentence is its tooltip and description.
  await expect(block.getByRole("button", { name: "Create a calendar…" })).toBeVisible();
  await expect(block.getByRole("button", { name: "Create a calendar…" })).toHaveAttribute("title", "No calendars on dav.example.test yet.");
  await expect(block.getByRole("button", { name: "Create a calendar…" })).toHaveAccessibleDescription("No calendars on dav.example.test yet.");
  await expect(block.locator("p")).toHaveCount(0);
  // The account that cannot create keeps the faint line, with no Create.
  await expect(page.locator('[data-dav-empty="52"]')).toHaveCount(0);
  await expect(page.getByText(/shop@shop\.example\.test/).first()).toBeVisible();
  await shoot(page, "cal-dav-empty");

  await block.getByRole("button", { name: "Create a calendar…" }).click();
  const dialog = page.getByRole("dialog", { name: "Create a calendar" });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator("[data-create-on]")).toContainText("me@dav.example.test");
  await expect(dialog.locator("[data-create-on]")).toContainText("dav.example.test");
  await expect(dialog.getByLabel("Name")).toHaveValue("Calendar");
  await expect(dialog.getByRole("radio")).toHaveCount(8);
  await expect(dialog.getByText("It is created on the server, so it also appears in other apps that use this account.")).toBeVisible();
  await shoot(page, "cal-dav-create");

  await dialog.getByLabel("Name").fill("");
  await expect(dialog.getByRole("button", { name: "Create" })).toBeDisabled();
  await dialog.getByLabel("Name").fill("Home");
  await dialog.getByRole("radio").nth(2).click();
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(dialog).toHaveCount(0);
  const [args] = await argsOf(page, "createCollection");
  expect(args?.[0]).toBe(51);
  expect(args?.[1]).toBe("calendar");
  expect(args?.[2]).toBe("Home");
  expect(typeof args?.[3]).toBe("string");
  // Listed at once, with "Creating…", and the empty block is gone.
  await expect(page.locator("[data-creating]").first()).toHaveText("Creating…");
  await expect(block).toHaveCount(0);
  await shoot(page, "cal-dav-creating");
});

test("Escape closes the create dialog without creating", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  await page.locator('[data-dav-empty="51"]').getByRole("button", { name: "Create a calendar…" }).click();
  await page.getByLabel("Name").press("Escape");
  await expect(page.getByRole("dialog", { name: "Create a calendar" })).toHaveCount(0);
  expect(await calls(page)).not.toContain("createCollection");
});

test("offline, a new calendar waits for the server", async ({ page }) => {
  await setup(page, { waiting: true });
  await openCalendar(page);
  await page.locator('[data-dav-empty="51"]').getByRole("button", { name: "Create a calendar…" }).click();
  await page.getByRole("dialog", { name: "Create a calendar" }).getByRole("button", { name: "Create" }).click();
  await expect(page.locator("[data-waiting]").first()).toHaveText("Waiting");
  await expect(page.locator("[data-waiting]").first()).toHaveAttribute("title", "Waiting to create Calendar on dav.example.test");
  await shoot(page, "cal-dav-waiting");
});

test("a refused create shows a red line with Try again", async ({ page }) => {
  await setup(page, { refused: true });
  await openCalendar(page);
  const line = page.locator('[data-refused-create="7"]');
  await expect(line).toHaveText("Couldn't create Calendar: the server does not allow it.");
  await page.locator('[data-retry-create="7"]').click();
  await expect.poll(() => argsOf(page, "retryCreateCollection")).toEqual([[51, 7]]);
  await shoot(page, "cal-dav-refused");
});

for (const [kind, text, actions] of [
  ["auth", "Can't sign in to dav.example.test. The server refused the password.", ["Update password…"]],
  ["network", /^Can't connect to dav\.example\.test\. Checked \d{1,2}:\d\d( [AP]M)?\.$/, ["Try again", "Server settings…"]],
  ["other", /^dav\.example\.test answered with an error\. Checked \d{1,2}:\d\d( [AP]M)?\.$/, ["Try again", "Report a problem…"]],
] as const) {
  test(`a first-sync error (${kind}) replaces the empty state`, async ({ page }) => {
    await setup(page, { sync: { error: kind, checkedAt: new Date(2026, 10, 18, 10, 38).getTime() } });
    await openCalendar(page);
    const block = page.locator('[data-dav-empty="51"]');
    await expect(block).toHaveAttribute("data-tone", "error");
    await expect(block.getByRole("alert")).toHaveText(text);
    await expect(block).not.toContainText("No calendars");
    await expect(block.locator("[data-empty-action]")).toHaveText([...actions]);
    await shoot(page, `cal-dav-sync-error-${kind}`);
    if (kind !== "auth") {
      await block.getByRole("button", { name: "Try again" }).click();
      await expect.poll(() => calls(page)).toContain("refreshSubscription");
    }
  });
}

test("an account whose server creates address books offers one in Contacts", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Contacts" }).first().click();
  const block = page.locator('[data-dav-empty="51"]');
  await expect(block.getByRole("button", { name: "Create an address book…" })).toHaveAttribute("title", "No address books on dav.example.test yet.");
  await expect(block.locator("p")).toHaveCount(0);
  await expect(page.locator('[data-dav-empty="52"]')).toHaveCount(0);
  await block.getByRole("button", { name: "Create an address book…" }).click();
  const dialog = page.getByRole("dialog", { name: "Create an address book" });
  await expect(dialog.getByLabel("Name")).toHaveValue("Contacts");
  await expect(dialog.getByRole("radio")).toHaveCount(0);
  await shoot(page, "contacts-dav-empty");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect.poll(() => argsOf(page, "createCollection")).toEqual([[51, "contacts", "Contacts", null]]);
  await expect(page.locator("[data-creating]").first()).toHaveText("Creating…");
});

async function addDavSheet(page: Page) {
  await pinClock(page);
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: /Add account/ }).first().click();
  await page.getByRole("radio", { name: /Calendars and contacts/ }).click();
  await page.locator("[data-dav-email]").fill("me@home.example.test");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.locator("[data-dav-found]")).toBeVisible();
}

test("Add account offers to create a calendar and an address book, ticked by default", async ({ page }) => {
  await addDavSheet(page);
  const box = page.getByRole("checkbox", { name: /Create a calendar and an address book if the server has none/ });
  await expect(box).toBeChecked();
  await expect(page.getByText('Named "Calendar" and "Contacts". You can rename them later.')).toBeVisible();
  await shoot(page, "settings-add-account-dav-empty");
  await page.locator("[data-dav-password]").fill("synthetic");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect.poll(() => argsOf(page, "addDavAccount")).toHaveLength(1);
  const [[request]] = (await argsOf(page, "addDavAccount")) as [[{ createMissing?: boolean }]];
  expect(request.createMissing).toBe(true);
});

test("unticked, Add account creates nothing", async ({ page }) => {
  await addDavSheet(page);
  await page.getByRole("checkbox", { name: /Create a calendar and an address book/ }).uncheck();
  await page.locator("[data-dav-password]").fill("synthetic");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect.poll(() => argsOf(page, "addDavAccount")).toHaveLength(1);
  const [[request]] = (await argsOf(page, "addDavAccount")) as [[{ createMissing?: boolean }]];
  expect(request.createMissing).toBe(false);
});
