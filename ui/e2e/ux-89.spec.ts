/**
 * Card ux-89: where a new event starts. Settings, Calendar has "New events go
 * to" (the calendar used last, or one calendar); the event editor names the
 * calendar and its account, explains the choice in its list, and the list
 * floats at the top layer of the window ("Dropdowns in dialogs and sheets" in
 * docs/06-design-system.md). Two accounts: Work (Calendar, the server's
 * default; Team; Holidays, read-only) and Home (Family, Appointments).
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
  await page.addInitScript(() => {
    const cal = (id: number, name: string, o: Record<string, unknown> = {}) => ({
      id,
      name,
      isDefault: false,
      isVisible: true,
      mayWrite: true,
      mayDelete: true,
      color: null,
      colorPending: false,
      canSchedule: false,
      ...o,
    });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 2, name: "Home", username: "minh@home.example.test", isDefault: false, calendar: true, contacts: false },
      ],
      "calendar.listCalendars": (accountId: unknown) =>
        accountId === 1
          ? [cal(1, "Calendar", { isDefault: true }), cal(2, "Team"), cal(3, "Holidays", { mayWrite: false })]
          : [cal(101, "Family", { isDefault: true }), cal(102, "Appointments")],
      "calendar.listOccurrences": [],
    };
  });
});

const list = (page: Page) => page.getByRole("listbox");

async function openSettings(page: Page) {
  await page.goto("/?window=settings");
  await page.getByRole("button", { name: "Calendar" }).first().click();
}

async function openEditor(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  await page.getByRole("button", { name: /^New event/ }).first().click();
  const dialog = page.getByRole("dialog", { name: "New event" });
  await expect(dialog).toBeVisible();
  return dialog;
}

test("Settings offers the calendar used last, or one writable calendar by account", async ({ page }) => {
  await openSettings(page);
  const choice = page.getByRole("button", { name: /^New events go to/ });
  await expect(choice).toContainText("The calendar I used last");
  await choice.click();
  const pop = list(page);
  await expect(pop.getByRole("option", { name: "The calendar I used last" })).toHaveAttribute("aria-selected", "true");
  await expect(pop.getByText("Work", { exact: true })).toBeVisible();
  await expect(pop.getByText("Home", { exact: true })).toBeVisible();
  await expect(pop.getByRole("option", { name: /^Calendar Default on the server/ })).toBeVisible();
  // A read-only calendar is not on offer.
  await expect(pop.getByRole("option", { name: /Holidays/ })).toHaveCount(0);
  await pop.getByRole("option", { name: "Family" }).click();
  await expect(pop).toHaveCount(0);
  await expect(choice).toContainText("Family (Home)");
  expect(await page.evaluate(() => localStorage.getItem("calendarNewTarget"))).toBe('{"id":101,"name":"Family"}');
  await choice.click();
  await list(page).getByRole("option", { name: "The calendar I used last" }).click();
  expect(await page.evaluate(() => localStorage.getItem("calendarNewTarget"))).toBe("last");
});

test("Settings says when the chosen calendar is gone and where new events go meanwhile", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("calendarNewTarget", JSON.stringify({ id: 99, name: "Old team" })));
  await openSettings(page);
  await expect(page.getByText("Old team is no longer available. New events go to Calendar (Work) for now.")).toBeVisible();
});

test("the editor names the calendar and its account, and the list says why", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("calendarLastUsed", "2");
  });
  const dialog = await openEditor(page);
  const box = dialog.getByRole("button", { name: /^Calendar: / });
  await expect(box).toHaveText(/Team\s*·\s*Work/);
  await box.click();
  const pop = list(page);
  await expect(pop.getByRole("option", { name: /^Team Used last/ })).toHaveAttribute("aria-selected", "true");
  await expect(pop.getByRole("option", { name: /^Calendar Default on the server/ })).toBeVisible();
  await expect(pop.getByRole("option", { name: /^Holidays Read-only/ })).toBeDisabled();
  await expect(pop.getByRole("option", { name: "Choose where new events go…" })).toBeVisible();
  // Escape closes the list and keeps the editor.
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(box).toBeFocused();
});

test("the list floats above the dialog, with its right edge on the box", async ({ page }) => {
  const dialog = await openEditor(page);
  const box = dialog.getByRole("button", { name: /^Calendar: / });
  await box.click();
  const pop = list(page);
  await expect(pop).toBeVisible();
  // Under <body>, not inside the dialog that would clip it.
  expect(await pop.evaluate((el) => el.parentElement === document.body)).toBe(true);
  const b = (await box.boundingBox())!;
  const p = (await pop.boundingBox())!;
  expect(Math.abs(p.x + p.width - (b.x + b.width))).toBeLessThanOrEqual(1);
  expect(Math.abs(p.y - (b.y + b.height + 4))).toBeLessThanOrEqual(1);
  // It is the top element at its own centre: nothing of the dialog is drawn over it.
  expect(await pop.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  })).toBe(true);
});

test("in a short window the list opens where there is room, inside the window, and scrolls", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 300 });
  const dialog = await openEditor(page);
  await dialog.getByRole("button", { name: /^Calendar: / }).click();
  const p = (await list(page).boundingBox())!;
  expect(p.y).toBeGreaterThanOrEqual(0);
  expect(p.y + p.height).toBeLessThanOrEqual(300);
  expect(await list(page).evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
});

test("choosing a calendar in the editor is remembered as the one used last after Save", async ({ page }) => {
  const dialog = await openEditor(page);
  await dialog.getByRole("button", { name: /^Calendar: / }).click();
  await list(page).getByRole("option", { name: "Family" }).click();
  await expect(dialog.getByRole("button", { name: /^Calendar: / })).toHaveText(/Family\s*·\s*Home/);
  await dialog.getByLabel("Title").fill("Dentist");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem("calendarLastUsed"))).toBe("101");
});

test("a calendar hidden in the column can be the choice; the editor says it is hidden", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("calendarNewTarget", JSON.stringify({ id: 2, name: "Team" }));
    localStorage.setItem("calendarHidden", JSON.stringify({ "1": [2] }));
  });
  const dialog = await openEditor(page);
  await expect(dialog.getByRole("button", { name: /^Calendar: / })).toHaveText(/Team/);
  await expect(dialog.getByText("Team is hidden in the calendar view.")).toBeVisible();
});

test("Choose where new events go opens Settings, Calendar", async ({ page }) => {
  const dialog = await openEditor(page);
  await dialog.getByRole("button", { name: /^Calendar: / }).click();
  await list(page).getByRole("option", { name: "Choose where new events go…" }).click();
  await expect.poll(() => page.evaluate(() => (window.__nomailerStub?.calls as { method: string; args: unknown[] }[]).filter((c) => c.method === "openSettings").map((c) => c.args))).toEqual([["calendar"]]);
});
