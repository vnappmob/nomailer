/**
 * Cards p4-16 and p4-17: shared folders, calendars and address books, and
 * sending on behalf ("Shared mailboxes, calendars and address books,
 * delegation" in docs/02-architecture.md; "Shared folders, calendars and
 * delegation" in docs/06-design-system.md). The stub bridge has the user's
 * own account and a linked account shared by its owner.
 */
import { openDetails } from "./helpers";
import { expect, test, type Page } from "@playwright/test";

type Recorded = { method: string; args: unknown[] };

const argsOf = (page: Page, method: string) =>
  page.evaluate(
    (m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args),
    method,
  );

/** The stub's own account 1 and account 7, Team Mailbox, shared with it. */
async function sharedAccount(page: Page) {
  await page.addInitScript(() => {
    const identity = (id: number, name: string, email: string) => ({ id, name, email, htmlSignature: "", replySignature: null });
    const folder = (id: number, name: string, role: string | null, extra = {}) => ({
      id,
      name,
      role,
      parentId: null,
      total: 0,
      unread: 0,
      listComplete: true,
      ...extra,
    });
    const owner = ["mayReadItems", "mayAddItems", "mayRemoveItems", "maySetSeen", "maySetKeywords", "mayCreateChild", "mayRename", "mayDelete", "mayShare"];
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
        { id: 7, name: "Team Mailbox", username: "pilot@example.test", isDefault: false, parentId: 1, ownerEmail: "team@example.test", sendOnBehalf: true },
      ],
      listIdentities: (accountId: unknown) => (accountId === 1 ? [identity(1, "Pilot", "pilot@example.test")] : []),
      listMailboxes: (accountId: unknown) =>
        accountId === 7
          ? [
              folder(70, "Team inbox", "inbox", { readOnly: true, canShare: false, rights: ["mayReadItems"] }),
              folder(71, "Requests", null, { readOnly: false, canShare: false, rights: ["mayReadItems", "maySetSeen", "mayAddItems"] }),
            ]
          : [
              folder(1, "Inbox", "inbox", { rights: owner, canShare: true }),
              folder(2, "Drafts", "drafts", { rights: owner, canShare: true }),
              folder(3, "Sent", "sent", { rights: owner, canShare: true }),
              folder(5, "Trash", "trash", { rights: owner, canShare: true }),
              folder(6, "Projects", null, { rights: owner, canShare: true }),
            ],
      folderShares: (mailboxId: unknown) =>
        mailboxId === 6 ? [{ principalId: "p3", name: "Sam Example", email: "sam@example.test", preset: "reviewer", pending: false }] : [],
      sharedWithMe: (accountId: unknown) =>
        accountId === 1
          ? [
              {
                accountId: 7,
                name: "Team Mailbox",
                ownerEmail: "team@example.test",
                folders: [{ name: "Team inbox", preset: null }, { name: "Requests", preset: "editor" }],
                calendars: [{ name: "Team calendar", preset: "editor" }],
                addressBooks: [],
              },
            ]
          : [],
      loadDraft: {
        id: 100,
        accountId: 1,
        identityId: 1,
        to: "",
        cc: "",
        bcc: "",
        subject: "",
        bodyHtml: "",
        quote: null,
        sending: false,
        onBehalfOf: null,
      },
    };
  });
}

test("a shared mailbox is a tree of its own, marked Shared, with read-only folders locked", async ({ page }) => {
  await sharedAccount(page);
  await page.goto("/");
  // The account's header; Search folders rows also carry the account's name (D56).
  const team = page.locator("button.account", { hasText: /Team Mailbox/ });
  await expect(team).toBeVisible();
  await expect(team.locator(".shared-pill")).toHaveText("Shared");
  await team.click();
  const inbox = page.locator("[data-folder='70']");
  await expect(inbox).toBeVisible();
  await expect(inbox.getByLabel("Read only")).toBeVisible();
  await expect(page.locator("[data-folder='71']").getByLabel("Read only")).toHaveCount(0);
  // The shared folders offer no Share and no folder changes.
  await page.locator("[data-folder='71']").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Folder actions" });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Share folder…" })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: /Rename folder/ })).toHaveCount(0);
});

test("Share folder adds a person found in the directory and changes or removes a share", async ({ page }) => {
  await sharedAccount(page);
  await page.goto("/");
  await page.locator("[data-folder='6']").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Share folder…" }).click();
  const dialog = page.getByRole("dialog", { name: "Share “Projects”" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("list", { name: "Shared with" })).toContainText("Sam Example");

  await dialog.getByPlaceholder("Name or email address").fill("rob");
  await dialog.getByRole("option", { name: /Robin Example/ }).click();
  await dialog.getByLabel("Permission", { exact: true }).selectOption("editor");
  await dialog.getByRole("button", { name: "Add" }).click();
  await expect.poll(() => argsOf(page, "shareFolder")).toEqual([[6, "p2", "editor"]]);
  expect((await argsOf(page, "searchPrincipals")).at(-1)).toEqual([1, "rob"]);

  await dialog.getByLabel("Permission for Sam Example").selectOption("owner");
  await dialog.getByRole("button", { name: "Remove" }).click();
  await expect.poll(() => argsOf(page, "shareFolder")).toEqual([
    [6, "p2", "editor"],
    [6, "p3", "owner"],
    [6, "p3", null],
  ]);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("the composer offers sending on behalf of the shared mailbox's owner", async ({ page }) => {
  await sharedAccount(page);
  await page.goto("/?window=composer&draft=100");
  const from = page.locator("#compose-from");
  await expect(from).toBeVisible();
  const groups = await page.evaluate(() =>
    [...document.querySelectorAll("#compose-from optgroup")].map((g) => [
      (g as HTMLOptGroupElement).label,
      [...g.querySelectorAll("option")].map((o) => o.textContent?.trim()),
    ]),
  );
  expect(groups).toEqual([
    ["Test account", ["Pilot <pilot@example.test>"]],
    ["On behalf of", ["Team Mailbox <team@example.test>"]],
  ]);
  await from.selectOption({ label: "Team Mailbox <team@example.test>" });
  await expect(page.getByText("Recipients see: Pilot on behalf of Team Mailbox.")).toBeVisible();
  await page.locator("#compose-to").fill("avery@example.test");
  await page.locator("#compose-to").press("Enter");
  await page.getByRole("button", { name: /^Send/ }).click();
  await expect.poll(() => argsOf(page, "sendDraft")).toHaveLength(1);
  const [sent] = await argsOf(page, "sendDraft");
  expect(sent?.[1]).toMatchObject({ identityId: 1, onBehalfOf: { name: "Team Mailbox", email: "team@example.test" } });
  // On behalf goes out through the same account: no move.
  expect(await argsOf(page, "moveDraft")).toEqual([]);
});

test("Settings, Accounts lists what others share and hides the linked account", async ({ page }) => {
  await sharedAccount(page);
  await page.goto("/?window=settings&page=accounts");
  await openDetails(page, undefined, "Sharing");
  const shared = page.locator("[data-shared-with-me='1']");
  await expect(page.getByRole("tab", { name: "Sharing" })).toHaveAttribute("aria-selected", "true");
  // The form pattern of the sheet (card ux-68): a label column and the value.
  await expect(shared.locator("[data-shared-owner]")).toHaveText("Team Mailbox · team@example.test");
  await expect(shared).toContainText("2 folders, 1 calendar");
  await expect(shared.locator(".af-l", { hasText: "Folder “Team inbox”" })).toHaveCount(1);
  await expect(shared.locator(".af-l", { hasText: "Folder “Team inbox”" }).locator("+ .af-c")).toHaveText("Custom");
  await expect(shared.locator(".af-l", { hasText: "Folder “Requests”" }).locator("+ .af-c")).toHaveText("Editor");
  await expect(page.locator("[data-remove='7']")).toHaveCount(0);
});
