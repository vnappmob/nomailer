/**
 * Card ux-113: the quieter side panes (approved screens quiet-compare,
 * quiet-cal, quiet-cal-rest, quiet-contacts, quiet-fav and quiet-spec of the
 * Design Reference). The Calendar and Contacts lists lose their explanatory
 * lines: "Create a calendar…" is one row under the account, "read-only" is a
 * lock, and what the faint lines said sits behind an info button stuck to
 * the foot of the pane. Favourites, when empty, is its header with a [?].
 * The stub answers with a synthetic account on `dav.example.test` whose
 * server creates collections and one on `shop.example.test` whose does not.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

async function setup(page: Page) {
  await pinClock(page);
  await page.addInitScript(() => {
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
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      listAccounts: [
        { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        dav(51, "me@dav.example.test", "dav.example.test", true),
        dav(52, "shop@shop.example.test", "shop.example.test", false),
      ],
      "calendar.listCalendars": (account: number) =>
        account === 1
          ? [
              { id: 1, name: "Family", isDefault: true, isVisible: true, mayWrite: true, mayDelete: true, color: null, colorPending: false },
              { id: 2, name: "Holidays", isDefault: false, isVisible: true, mayWrite: false, mayDelete: false, color: null, colorPending: false },
            ]
          : [],
      "calendar.listOccurrences": [],
      listAddressBooks: (account: number) =>
        account === 1 ? [{ id: 1, name: "Personal", isDefault: true, mayWrite: false, contacts: 0, groups: [] }] : [],
      davSyncStates: [],
    };
  });
}

/** The text a person can see in `l`: the hidden descriptions for screen readers (`.sr`) are left out. */
const seen = (l: Locator) =>
  l.evaluate((e) => {
    const c = e.cloneNode(true) as HTMLElement;
    c.querySelectorAll(".sr").forEach((n) => n.remove());
    return c.innerText ?? c.textContent ?? "";
  });

const SHOTS = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env
  .NOMAILER_UX113_SHOTS;

/** Saves a screenshot when `NOMAILER_UX113_SHOTS` names a directory (the card's review against the design). */
async function shoot(page: Page, name: string) {
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/${name}.png` });
}

const rail = (page: Page) => page.getByRole("navigation", { name: "Modules" });

async function openCalendar(page: Page) {
  await page.goto("/");
  await rail(page).getByRole("button", { name: "Calendar" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.listCalendars");
}

test("Calendar: no explanation lines; Create is one row; read-only is a lock", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  const side = page.getByRole("complementary", { name: "Calendars" });
  expect(await seen(side)).not.toMatch(/no calendars|read-only/i);
  const create = side.getByRole("button", { name: "Create a calendar…" });
  await expect(create).toBeVisible();
  await expect(create).toHaveAccessibleDescription("No calendars on dav.example.test yet.");
  const box = await create.boundingBox();
  expect(Math.round(box?.height ?? 0)).toBe(30);
  const holidays = side.locator(".cal", { hasText: "Holidays" });
  await expect(holidays.getByRole("img", { name: "Read-only" })).toBeVisible();
  await expect(side.locator(".cal", { hasText: "Family" }).getByRole("img", { name: "Read-only" })).toHaveCount(0);
});

test("Calendar: the info button is icon only, accent while an account is hidden, and opens on click, hover and keys", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  const side = page.getByRole("complementary", { name: "Calendars" });
  const info = side.getByRole("button", { name: "About calendars: 2 accounts have none" });
  await expect(info).toBeVisible();
  await expect(info).toHaveText("");
  // Accent while an account is hidden from the list (shop cannot create one).
  const colourOf = (l: Locator) => l.evaluate((e) => getComputedStyle(e).color);
  const accent = await page.evaluate(() => {
    const p = document.createElement("span");
    p.style.color = "var(--accent)";
    document.body.append(p);
    const c = getComputedStyle(p).color;
    p.remove();
    return c;
  });
  const tertiary = await page.evaluate(() => {
    const p = document.createElement("span");
    p.style.color = "var(--text-tertiary)";
    document.body.append(p);
    const c = getComputedStyle(p).color;
    p.remove();
    return c;
  });
  expect(accent).not.toBe(tertiary);
  expect(await colourOf(info)).toBe(accent);
  await expect(side).toHaveAccessibleDescription(/me@dav\.example\.test has no calendars on dav\.example\.test yet\./);
  const dialog = page.getByRole("dialog", { name: "About calendars" });
  await expect(dialog).toHaveCount(0);
  await info.click();
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("me@dav.example.test has no calendars on dav.example.test yet.");
  await expect(dialog).toContainText("shop@shop.example.test has no calendars on its server. It can't create one here.");
  await expect(info).toHaveAttribute("aria-expanded", "true");
  await shoot(page, "cal-info");
  // Escape closes it and puts focus back on the button.
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(info).toBeFocused();
  // A click outside closes a pinned one.
  await info.click();
  await expect(dialog).toBeVisible();
  await page.getByRole("region", { name: "Calendar" }).click({ position: { x: 300, y: 300 } });
  await expect(dialog).toHaveCount(0);
  // Hover opens it after a moment, and leaving closes it.
  await info.hover();
  await expect(dialog).toBeVisible();
  await page.mouse.move(700, 300);
  await expect(dialog).toHaveCount(0);
  // The link opens the account's settings.
  await info.click();
  await dialog.getByRole("button", { name: "Account settings…" }).click();
  await expect(dialog).toHaveCount(0);
});

test("Calendar: the info button stays out of the way when there is nothing to say", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = { ...window.__nomailerStubOverrides, "calendar.listOccurrences": [] };
  });
  await pinClock(page);
  await openCalendar(page);
  await expect(page.getByRole("button", { name: /^About calendars/ })).toHaveCount(0);
});

test("Contacts: Create an address book is one row, the lock stays, the info button says the rest", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await rail(page).getByRole("button", { name: "Contacts" }).click();
  const books = page.getByRole("navigation", { name: "Address books" });
  expect(await seen(books)).not.toMatch(/no address books/i);
  const create = books.getByRole("button", { name: "Create an address book…" });
  await expect(create).toHaveAccessibleDescription("No address books on dav.example.test yet.");
  await expect(books.getByLabel("Read only")).toBeVisible();
  const info = books.getByRole("button", { name: "About address books: 2 accounts have none" });
  await info.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "About address books" });
  await shoot(page, "contacts-info");
  await expect(dialog).toContainText("shop@shop.example.test has no address books on its server. It can't create one here.");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("Favourites: empty is the header and a [?]; with an entry the [?] shows on hover", async ({ page }) => {
  await page.goto("/");
  const pane = page.locator("#pane-folders");
  const heading = pane.locator(".favourites").first();
  expect(await seen(heading.locator("ul"))).toBe("");
  const help = pane.getByRole("button", { name: "About Favourites" });
  await expect(help).toBeVisible();
  await expect(pane.getByRole("list", { name: "Favourites" })).toHaveAccessibleDescription(/Right-click a folder and choose Add to Favourites/);
  await shoot(page, "fav-empty");
  await help.focus();
  await shoot(page, "fav-tip");
  await expect(page.getByRole("tooltip").filter({ hasText: "Right-click a folder and choose Add to Favourites. Right-click a favourite to remove it." })).toBeVisible();
  await page.keyboard.press("Escape");
  // One favourite: the [?] hides until the pointer is on the header.
  await pane.getByRole("button", { name: /^Sent/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Add to Favourites" }).click();
  await expect(help).toBeHidden();
  await pane.getByRole("button", { name: "Favourites", exact: true }).hover();
  await expect(help).toBeVisible();
});

/** The strip's and the ⓘ's place against the pane that holds it (card ux-122). */
async function stripIn(pane: Locator) {
  return pane.evaluate((p) => {
    const box = p.getBoundingClientRect();
    const foot = p.querySelector("[data-pane-info]")?.getBoundingClientRect();
    const ib = p.querySelector("[data-pane-info] button")?.getBoundingClientRect();
    if (!foot || !ib) return null;
    return {
      left: foot.left - box.left,
      right: box.right - foot.right - (p.offsetWidth - p.clientWidth),
      bottom: box.bottom - foot.bottom,
      ibLeft: ib.left - box.left,
      ibBottom: box.bottom - ib.bottom,
    };
  });
}

/** Checks the open popover lies inside the window and that nothing covers it at its corners. */
async function popoverUncovered(page: Page, name: string) {
  const dialog = page.getByRole("dialog", { name });
  await expect(dialog).toBeVisible();
  const r = await dialog.evaluate((d) => {
    const b = d.getBoundingClientRect();
    const at = (x: number, y: number) => d.contains(document.elementFromPoint(x, y));
    return {
      inside: b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight,
      corners: [at(b.left + 4, b.top + 4), at(b.right - 4, b.top + 4), at(b.right - 4, b.bottom - 4), at(b.left + 4, b.bottom - 4)],
      rightPart: at(b.right - 10, b.top + b.height / 2),
    };
  });
  expect(r).toEqual({ inside: true, corners: [true, true, true, true], rightPart: true });
}

test("The info strip spans the pane and sits on its foot alike in Calendar and Contacts; its popover is never covered", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  const side = page.getByRole("complementary", { name: "Calendars" });
  const cal = await stripIn(side);
  expect(cal).toEqual({ left: 0, right: 0, bottom: 0, ibLeft: 8, ibBottom: 4 });
  // Hover, as the founder did: the popover reaches past the pane over the grid.
  await side.getByRole("button", { name: /^About calendars/ }).hover();
  await popoverUncovered(page, "About calendars");
  await shoot(page, "ux-122-cal-hover");
  await page.mouse.move(700, 300);
  await expect(page.getByRole("dialog", { name: "About calendars" })).toHaveCount(0);

  await rail(page).getByRole("button", { name: "Contacts" }).click();
  const books = page.getByRole("navigation", { name: "Address books" });
  await expect(books.getByRole("button", { name: /^About address books/ })).toBeVisible();
  expect(await stripIn(books)).toEqual(cal);
  await books.getByRole("button", { name: /^About address books/ }).hover();
  await popoverUncovered(page, "About address books");
  await shoot(page, "ux-122-contacts-hover");
  // Keys still work while focus is inside the popover, which now lives in `body`.
  await books.getByRole("button", { name: /^About address books/ }).click();
  const dialog = page.getByRole("dialog", { name: "About address books" });
  await dialog.getByRole("button", { name: "Account settings…" }).focus();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(books.getByRole("button", { name: /^About address books/ })).toBeFocused();
});

test("Calendar: an account header starts right after its colour bar, as in Mail's folder pane", async ({ page }) => {
  await setup(page);
  await openCalendar(page);
  const side = page.getByRole("complementary", { name: "Calendars" });
  const header = side.locator("button.group.coloured").first();
  await expect(header).toBeVisible();
  const r = await header.evaluate((h) => {
    const box = h.getBoundingClientRect();
    const bar = getComputedStyle(h, "::before");
    const barRight = box.left + parseFloat(bar.left) + parseFloat(bar.width);
    const chevron = h.querySelector(".chevron")?.getBoundingClientRect();
    return { justify: getComputedStyle(h).justifyContent, gap: Math.round((chevron?.left ?? 0) - barRight) };
  });
  expect(r.justify).toBe("flex-start");
  expect(r.gap).toBeLessThanOrEqual(8);
  expect(r.gap).toBeGreaterThanOrEqual(0);
});
