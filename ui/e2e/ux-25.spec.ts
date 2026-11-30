/**
 * Card ux-25: the address book picker ("Address book picker" in
 * docs/02-architecture.md, D70). The stub bridge has one address book
 * (four contacts, one without an address, and the group "Project team").
 */
import { expect, test, type Page } from "@playwright/test";
import { pinClock } from "./helpers";

test.beforeEach(async ({ page }) => {
  await pinClock(page);
});

async function directory(page: Page) {
  await page.addInitScript(() => {
    const dir = {
      state: "listed",
      refreshedAt: Date.now() - 60_000,
      entries: [
        { id: "a", kind: "individual", name: "Sam Directory", email: "sam@example.test", description: "Finance" },
        { id: "g", kind: "group", name: "Sales team", email: "sales@example.test", description: null },
        { id: "r", kind: "location", name: "Room B", email: "room-b@example.test", description: null },
      ],
    };
    window.__nomailerStubOverrides = { directoryList: dir, refreshDirectory: dir };
  });
}

async function composer(page: Page) {
  await page.goto("/?window=composer&draft=100");
  await expect(page.locator("#compose-to")).toBeVisible();
}

const dialog = (page: Page) => page.getByRole("dialog", { name: "Select recipients" });

test("the To label and the shortcut open the dialog; Escape closes it and returns the focus", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "To", exact: true }).click();
  await expect(dialog(page)).toBeVisible();
  await expect(dialog(page).getByRole("searchbox")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "To", exact: true })).toBeFocused();

  await page.locator("#compose-to").focus();
  await page.keyboard.press("ControlOrMeta+Shift+B");
  await expect(dialog(page)).toBeVisible();
});

test("a contact goes to To, a group to Cc, and OK fills the fields", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "To", exact: true }).click();
  const list = dialog(page).getByRole("listbox", { name: "Entries" });
  await list.getByRole("option", { name: /Avery Example/ }).click();
  await dialog(page).getByRole("button", { name: "To →", exact: true }).click();
  await expect(dialog(page).getByRole("status")).toHaveText("1 added to To.");
  await list.getByRole("option", { name: /Project team/ }).click();
  await dialog(page).getByRole("button", { name: "Cc →", exact: true }).click();
  await expect(dialog(page).getByRole("group", { name: "Cc recipients", exact: true })).toContainText("Casey Sample");
  await dialog(page).getByRole("button", { name: "OK" }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("group", { name: "To", exact: true })).toContainText("Avery Example");
  // Choosing Cc shows the Cc field, holding the group's two members.
  const cc = page.getByRole("group", { name: "Cc", exact: true });
  await expect(cc).toContainText("Avery Example");
  await expect(cc).toContainText("Casey Sample");
});

test("Cancel changes nothing, and a contact without an address is skipped with a note", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "To", exact: true }).click();
  const list = dialog(page).getByRole("listbox", { name: "Entries" });
  await list.getByRole("option", { name: /Dana Test/ }).click();
  await dialog(page).getByRole("button", { name: "To →", exact: true }).click();
  await expect(dialog(page).getByRole("status")).toContainText("1 without an email address skipped");
  await list.getByRole("option", { name: /Blake Example/ }).click();
  await dialog(page).getByRole("button", { name: "Bcc →", exact: true }).click();
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("group", { name: "To", exact: true })).not.toContainText("Blake");
  await expect(page.locator("#compose-bcc")).toHaveCount(0);
});

test("search narrows the list; the directory offers people and lists, not rooms", async ({ page }) => {
  await directory(page);
  await composer(page);
  await page.getByRole("button", { name: "To", exact: true }).click();
  await dialog(page).getByRole("combobox", { name: "Look in" }).selectOption({ label: "Directory" });
  const list = dialog(page).getByRole("listbox", { name: "Entries" });
  await expect(list.getByRole("option")).toHaveCount(2);
  await expect(list).not.toContainText("Room B");
  await dialog(page).getByRole("searchbox").fill("sales");
  await expect(list.getByRole("option")).toHaveCount(1);
  await list.getByRole("option", { name: /Sales team/ }).dblclick();
  await expect(dialog(page).getByRole("group", { name: "To recipients", exact: true })).toContainText("Sales team");
  await dialog(page).getByRole("searchbox").fill("zzz");
  await expect(list).toContainText("Nothing matches");
});

test("keyboard only: arrows, Space and Shift extend the selection, Enter adds to the opening field", async ({ page }) => {
  await composer(page);
  await page.getByRole("button", { name: "Bcc", exact: true }).count(); // Cc/Bcc are hidden until shown
  await page.getByRole("button", { name: "Cc/Bcc" }).click();
  await page.getByRole("button", { name: "Bcc", exact: true }).click();
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("ArrowDown"); // from the search box into the list
  const list = dialog(page).getByRole("listbox", { name: "Entries" });
  await expect(list).toBeFocused();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(list.getByRole("option", { selected: true })).toHaveCount(3);
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("group", { name: "Bcc recipients", exact: true })).toContainText("Avery Example");
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("button", { name: "To →", exact: true })).toBeDisabled();
  await dialog(page).getByRole("button", { name: "Remove Avery Example from Bcc" }).click();
  await expect(dialog(page).getByRole("group", { name: "Bcc recipients", exact: true })).not.toContainText("Avery Example");
});
