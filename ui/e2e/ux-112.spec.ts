/**
 * Card ux-112: grouped context menus ("Context menus" in
 * docs/06-design-system.md). The message menu in groups with side submenus
 * opened by the mouse and by the keyboard, the heading row of a bulk menu, and
 * the new menus of a calendar event and a contact.
 */
import { expect, test, type Page } from "@playwright/test";
import { calls, pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

/** The stub's folders plus a Junk folder, which the Junk row needs. */
const withJunk = () => {
  window.__nomailerStubOverrides = {
    ...window.__nomailerStubOverrides,
    listMailboxes: [
      { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
      { id: 4, name: "Archive", role: "archive", parentId: null, total: 0, unread: 0, listComplete: true },
      { id: 5, name: "Trash", role: "trash", parentId: null, total: 0, unread: 0, listComplete: true },
      { id: 7, name: "Junk Email", role: "junk", parentId: null, total: 2, unread: 0, listComplete: true },
    ],
  };
};

async function openInbox(page: Page) {
  await page.addInitScript(withJunk);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

/** The names of the top-level rows of a menu, with "|" where a separator falls. */
async function shape(page: Page, name: string): Promise<string[]> {
  return page.getByRole("menu", { name, exact: true }).first().evaluate((menu) => {
    const out: string[] = [];
    for (const li of Array.from(menu.querySelectorAll(":scope > li"))) {
      if (li.getAttribute("role") === "separator") out.push("|");
      else if (li.classList.contains("heading")) out.push(`# ${li.textContent?.trim()}`);
      else {
        const b = li.querySelector(":scope > button");
        const text = b?.querySelector(".text")?.textContent?.trim() ?? "";
        if (text) out.push(text);
      }
    }
    return out;
  });
}

test("a message menu is five groups with a separator between each", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu).toBeVisible();
  const rows = await shape(page, "Message actions");
  expect(rows[0]).toBe("Reply");
  expect(rows.at(-1)).toBe("Delete");
  expect(rows).toEqual(expect.arrayContaining(["Reply all", "Forward", "Follow up", "Move to", "Archive", "Categorize", "Snooze", "More", "Junk"]));
  // No separator first, last or twice in a row.
  expect(rows[0]).not.toBe("|");
  expect(rows.at(-1)).not.toBe("|");
  expect(rows.join(",")).not.toContain("|,|");
  expect(rows.filter((r) => r === "|").length).toBeGreaterThanOrEqual(4);
  // The one-message commands that moved into More are not on the first level.
  expect(rows).not.toContain("Forward as attachment");
  expect(rows).not.toContain("Save as .eml…");
  await expect(menu.getByRole("menuitem", { name: "Delete" })).toHaveClass(/danger/);
});

test("a submenu opens beside the menu, overlapping it by 4 px, level with its row, without replacing the menu", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  const row = menu.getByRole("menuitem", { name: /^More/ });
  await row.hover();
  const sub = page.getByRole("menu", { name: "More", exact: true });
  await expect(sub).toBeVisible();
  // The parent stays.
  await expect(menu.getByRole("menuitem").first()).toBeVisible();
  const m = (await menu.boundingBox())!;
  const s = (await sub.boundingBox())!;
  const r = (await row.boundingBox())!;
  expect(Math.abs(s.x - (m.x + m.width - 4))).toBeLessThanOrEqual(1);
  // Its first row lines up with the row that opened it (5 px of padding and border above).
  expect(Math.abs(s.y + 5 - r.y)).toBeLessThanOrEqual(2);
  await expect(sub.getByRole("menuitem", { name: "Forward as attachment" })).toBeVisible();
  await expect(sub.getByRole("menuitem", { name: "Save as .eml…" })).toBeVisible();
  // Another row with a submenu replaces it; one without closes it.
  await menu.getByRole("menuitem", { name: /^Junk/ }).hover();
  await expect(page.getByRole("menu", { name: "Junk", exact: true })).toBeVisible();
  await expect(sub).toBeHidden();
  await menu.getByRole("menuitem").first().hover();
  await expect(page.getByRole("menu", { name: "Junk", exact: true })).toBeHidden();
});

test("a submenu flips to the left when there is no room on the right", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openInbox(page);
  const box = (await page.locator("button.row").first().boundingBox())!;
  // Open the menu so close to the right edge that the menu itself is moved in and the submenu has no room.
  await page.locator("button.row").first().evaluate(
    (row, at) => row.dispatchEvent(new MouseEvent("contextmenu", { clientX: 1270, clientY: at, bubbles: true, cancelable: true, button: 2 })),
    box.y + 10,
  );
  const menu = page.getByRole("menu", { name: "Message actions" });
  await menu.getByRole("menuitem", { name: /^More/ }).hover();
  const sub = page.getByRole("menu", { name: "More", exact: true });
  await expect(sub).toBeVisible();
  const m = (await menu.boundingBox())!;
  const s = (await sub.boundingBox())!;
  expect(s.x + s.width).toBeLessThanOrEqual(m.x + 4 + 1);
});

test("Right or Enter opens a submenu, Left or Escape closes only the submenu", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  const more = menu.getByRole("menuitem", { name: /^More/ });
  const sub = page.getByRole("menu", { name: "More", exact: true });
  await more.focus();
  await page.keyboard.press("ArrowRight");
  await expect(sub).toBeVisible();
  await expect(sub.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(sub.getByRole("menuitem").nth(1)).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(sub).toBeHidden();
  await expect(more).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(sub).toBeVisible();
  await expect(sub.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(sub).toBeHidden();
  await expect(menu).toBeVisible();
  await expect(more).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
});

test("a choice in a submenu runs its action: Mark as junk", async ({ page }) => {
  await openInbox(page);
  await page.locator("button.row").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await menu.getByRole("menuitem", { name: /^Junk/ }).click();
  await page.getByRole("menu", { name: "Junk", exact: true }).getByRole("menuitem", { name: "Mark as junk" }).click();
  await expect.poll(() => calls(page)).toContain("markJunk");
});

test("the menu of several messages starts with a heading the keys skip", async ({ page }) => {
  await openInbox(page);
  const rows = page.locator("button.row");
  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ["Shift"] });
  await rows.nth(0).click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Message actions" });
  await expect(menu).toBeVisible();
  const shaped = await shape(page, "Message actions");
  expect(shaped[0]).toBe("# 2 messages");
  expect(shaped[1]).not.toBe("|");
  expect(shaped).not.toContain("Reply");
  expect(shaped.at(-1)).toBe("Delete");
  // The heading is no button, and the first row takes the focus.
  await expect(menu.getByRole("menuitem", { name: /messages/ })).toHaveCount(0);
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(menu.getByRole("menuitem").last()).toBeFocused();
  // Follow up opens beside the menu for the whole selection.
  await menu.getByRole("menuitem", { name: /^Follow up/ }).hover();
  await expect(page.getByRole("menu", { name: "Follow up", exact: true })).toBeVisible();
});

/** A meeting someone else organizes, with two attendees. */
async function invitedEvent(page: Page) {
  await page.addInitScript(() => {
    let status = "needs-action";
    window.__nomailerStubOverrides = {
      ...window.__nomailerStubOverrides,
      "calendar.loadEvent": () => ({
        eventId: 21,
        recurrenceId: null,
        calendarIds: [1],
        title: "Team meeting",
        description: null,
        location: "Room 1",
        start: "2027-03-12T10:00:00",
        end: "2027-03-12T11:00:00",
        timeZone: null,
        allDay: false,
        recurring: false,
        repeat: null,
        repeatCustom: false,
        reminderMinutes: 15,
        participants: [],
        organizer: "board@example.test",
        myStatus: status,
        mayWrite: true,
        mayDelete: true,
        attendees: [{ email: "ann@example.test", name: "Ann", status: "accepted" }],
        isOrganizer: false,
        canNotify: false,
        canRespond: true,
        showAs: "busy",
        private: false,
        categories: [],
      }),
      "calendar.respondEvent": (_id: unknown, response: string) => {
        status = response;
        return { replyQueued: true, noReplyFor: null };
      },
    };
  });
}

test("right-click on an event opens its menu; Accept answers the invitation", async ({ page }) => {
  await invitedEvent(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const event = page.locator(".event", { hasText: "Team meeting" }).first();
  await event.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Event actions" });
  await expect(menu).toBeVisible();
  const rows = await shape(page, "Event actions");
  expect(rows).toEqual(["Open", "|", "Accept", "Tentative", "Decline", "|", "Show as", "Categorize", "Private", "|", "Email attendees", "|", "Delete"]);
  // Private is the organizer's to set.
  await expect(menu.getByRole("menuitemcheckbox", { name: "Private" })).toBeDisabled();
  await menu.getByRole("menuitem", { name: /^Show as/ }).hover();
  await expect(page.getByRole("menu", { name: "Show as", exact: true }).getByRole("menuitemradio")).toHaveText([/^Free/, /Busy/]);
  await menu.getByRole("menuitemcheckbox", { name: "Accept" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.respondEvent");
});

test("an event menu opens from the keyboard and Delete removes the event", async ({ page }) => {
  await invitedEvent(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Calendar" }).first().click();
  const event = page.locator(".event", { hasText: "Team meeting" }).first();
  await event.focus();
  await page.keyboard.press("Shift+F10");
  const menu = page.getByRole("menu", { name: "Event actions" });
  await expect(menu).toBeVisible();
  await menu.getByRole("menuitem", { name: "Delete" }).click();
  await expect.poll(() => calls(page)).toContain("calendar.deleteEvent");
});

test("right-click on a contact opens its menu", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
  await page.getByRole("button", { name: "Contacts" }).first().click();
  const person = page.getByRole("button", { name: /Avery Example/ }).first();
  await person.click({ button: "right" });
  const menu = page.getByRole("menu", { name: /Actions for / });
  await expect(menu).toBeVisible();
  const rows = await page.getByRole("menu", { name: /Actions for / }).first().evaluate((m) =>
    Array.from(m.querySelectorAll(":scope > li")).map((li) =>
      li.getAttribute("role") === "separator" ? "|" : (li.querySelector(".text")?.textContent?.trim() ?? ""),
    ),
  );
  expect(rows).toEqual(["New message", "|", "Edit", "Add to group", "Export card…", "|", "Delete"]);
  await expect(menu.getByRole("menuitem", { name: "Delete" })).toHaveClass(/danger/);
  await menu.getByRole("menuitem", { name: /^Add to group/ }).hover();
  await expect(page.getByRole("menu", { name: "Add to group", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
});
