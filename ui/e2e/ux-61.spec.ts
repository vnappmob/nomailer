/**
 * Card ux-61 (D66): copying a folder to another of the user's accounts,
 * from the folder's context menu or by dragging the folder onto another
 * account's folder, and a copy job on the import page. Against the stub
 * bridge, with Old mail (open, IMAP), Work (JMAP), a linked Team mailbox
 * and Holidays (a calendar subscription without mail). See "Copying a
 * folder to another account" in docs/02-architecture.md.
 */
import { expect, test, type Page } from "@playwright/test";
import { dragWithMouse } from "./helpers";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

async function accounts(page: Page, refuse = false) {
  await page.addInitScript((refuse) => {
    const folder = (id: number, name: string, role: string | null, total: number, parentId: number | null = null, extra = {}) => ({
      id,
      name,
      role,
      parentId,
      total,
      unread: 0,
      listComplete: true,
      ...extra,
    });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Old mail", username: "minh@old.example.test", isDefault: true },
        { id: 2, name: "Work", username: "minh@example.test", isDefault: false },
        { id: 3, name: "Team Mailbox", username: "minh@example.test", isDefault: false, parentId: 2, ownerEmail: "team@example.test" },
        { id: 4, name: "Holidays", username: "holidays", isDefault: false, mail: false, calendar: true },
      ],
      listMailboxes: (accountId: unknown) =>
        ({
          1: [
            folder(11, "Inbox", "inbox", 120),
            folder(12, "Projects", null, 30),
            folder(13, "Sub", null, 4, 12),
            folder(14, "Archive 2014", null, 900, null, { backfill: { stored: 120, done: false } }),
          ],
          2: [
            folder(21, "Inbox", "inbox", 5),
            folder(22, "Archive", "archive", 0),
            folder(23, "Read only", null, 0, null, { readOnly: true }),
          ],
          3: [folder(31, "Inbox", "inbox", 2)],
        })[accountId as number] ?? [],
      ...(refuse
        ? {
            copyFolderToAccount: () => {
              throw new Error("Another import is not finished. Resume or discard it first.");
            },
          }
        : {}),
    };
  }, refuse);
}

test("Copy to account copies a folder with its subfolders into another own account", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await page.locator("[data-folder='12']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy to account…" }).click();
  const dialog = page.getByRole("dialog", { name: "Copy to another account" });
  await expect(dialog).toContainText("The 30 messages in “Projects” are copied with their read state, flags and dates.");
  // Only another own account with mail: not the linked mailbox or the subscription.
  await expect(dialog.getByLabel("Account").locator("option")).toHaveText(["Work · minh@example.test"]);
  // Its server folders that take mail, after the top level.
  await expect(dialog.getByLabel("Copy into").locator("option")).toHaveText(["Top level", /Inbox/, /Archive/]);
  await expect(dialog.getByLabel("Include subfolders")).toBeChecked();
  await expect(dialog).toContainText("If “Projects” already exists there, the messages go into it");
  await dialog.getByLabel("Copy into").selectOption("22");
  await dialog.getByRole("button", { name: "Copy" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await argsOf(page, "copyFolderToAccount")).toEqual([[12, true, 2, 22]]);
  await expect(page.getByText("Copying Projects to Work. Progress is in Settings, Import data files.")).toBeVisible();

  // Without subfolders, to the top level.
  await page.locator("[data-folder='12']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy to account…" }).click();
  await dialog.getByLabel("Include subfolders").uncheck();
  await dialog.getByRole("button", { name: "Copy" }).click();
  expect((await argsOf(page, "copyFolderToAccount"))[1]).toEqual([12, false, 2, null]);
});

test("a folder still listing cannot be copied, and a refusal stays in the dialog", async ({ page }) => {
  await accounts(page, true);
  await page.goto("/");
  await page.locator("[data-folder='14']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy to account…" }).click();
  const dialog = page.getByRole("dialog", { name: "Copy to another account" });
  await expect(dialog.locator("[data-copy-listing]")).toContainText("“Archive 2014” is still downloading its message list.");
  await expect(dialog.getByRole("button", { name: "Copy" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);

  // The linked mailbox's folders offer no copy (its section starts collapsed).
  await page.locator("[data-account-twisty='3']").click();
  await page.locator("[data-folder='31']").click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Add to Favourites" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Copy to account…" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  await page.locator("[data-folder='12']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy to account…" }).click();
  await dialog.getByRole("button", { name: "Copy" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("Another import is not finished. Resume or discard it first.");
  await expect(dialog).toBeVisible();
});

test("dragging a folder onto another account's folder or header opens the copy, never a move", async ({ page }) => {
  await accounts(page);
  await page.goto("/");
  await page.locator("[data-folder='11']").click();
  // The Inbox cannot be moved, but it can be copied: onto Work's Archive.
  await dragWithMouse(page, page.locator("[data-folder='11']"), page.locator("[data-folder='22']"), 8);
  const dialog = page.getByRole("dialog", { name: "Copy to another account" });
  await expect(dialog).toContainText("The 120 messages in “Inbox”");
  await expect(dialog.getByLabel("Account")).toHaveValue("2");
  await expect(dialog.getByLabel("Copy into")).toHaveValue("22");
  await expect(dialog.getByLabel("Include subfolders")).toHaveCount(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(await argsOf(page, "moveMailbox")).toEqual([]);

  // Onto Work's header: the top level.
  await dragWithMouse(page, page.locator("[data-folder='12']"), page.locator("[data-account='2']"), 8);
  await expect(dialog.getByLabel("Copy into")).toHaveValue("");
  await dialog.getByRole("button", { name: "Copy" }).click();
  expect(await argsOf(page, "copyFolderToAccount")).toEqual([[12, true, 2, null]]);

  // Onto the linked mailbox's folder: nothing.
  await page.locator("[data-account-twisty='3']").click();
  await dragWithMouse(page, page.locator("[data-folder='12']"), page.locator("[data-folder='31']"), 8);
  await expect(dialog).toHaveCount(0);
});

test("an unfinished copy job is worded as a copy on the import page", async ({ page }) => {
  await page.addInitScript(() => {
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Old mail", username: "minh@old.example.test", isDefault: true },
        { id: 2, name: "Work", username: "minh@example.test", isDefault: false },
      ],
      importJobs: [
        {
          id: 9,
          accountId: 2,
          kind: "copy",
          sourceAccountId: 1,
          name: "Projects",
          size: 0,
          target: "Projects",
          state: "paused",
          active: false,
          error: null,
          total: 34,
          done: 30,
          failed: 1,
          skipped: 3,
        },
      ],
      importReport: {
        job: {
          id: 9,
          accountId: 2,
          kind: "copy",
          sourceAccountId: 1,
          name: "Projects",
          size: 0,
          target: "Projects",
          state: "paused",
          active: false,
          error: null,
          total: 34,
          done: 30,
          failed: 1,
          skipped: 3,
        },
        folders: [
          {
            path: "Projects",
            kind: "mail",
            selected: true,
            sourceItems: 30,
            imported: 27,
            skipped: 3,
            failed: 0,
            waiting: 0,
            serverTotal: 30,
            error: null,
            classes: [{ state: "skipped", class: "already in the folder", count: 3 }],
          },
          {
            path: "Projects/Sub",
            kind: "mail",
            selected: true,
            sourceItems: 4,
            imported: 3,
            skipped: 0,
            failed: 1,
            waiting: 0,
            serverTotal: 3,
            error: null,
            classes: [{ state: "failed", class: "refused: invalidEmail", count: 1 }],
          },
        ],
      },
    };
  });
  await page.goto("/?window=settings#import");
  const dialog = page.getByRole("dialog", { name: "Copy to another account" });
  await expect(dialog.locator("[data-import-source]")).toHaveText("Projects, copied from Old mail into Work.");
  await expect(dialog).toContainText("30 copied, 3 skipped, 1 failed, of 34 messages.");
  await expect(dialog).toContainText("This copy is stopped. Resume continues where it stopped, without copying anything twice.");
  await dialog.locator("summary").click();
  await expect(dialog.getByRole("columnheader", { name: "In folder" })).toBeVisible();
  await expect(dialog).toContainText("skipped: already in the folder (3)");
  await expect(dialog).toContainText("Skipped messages were already in the folder they were copied to");
});
