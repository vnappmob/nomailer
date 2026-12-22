/**
 * Card ux-129: the list stays stable while the user deletes messages and the
 * shell announces synced mail at the same time ("Mail MVP slice 3", "The list
 * during changes" in docs/02-architecture.md). Two accounts whose rows the
 * stub's delete and snooze take out, as the store does; a test holds answers
 * back with `window.__wait` (milliseconds by method).
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen, pinClock } from "./helpers";

type Recorded = { method: string; args: unknown[] };
type Seen = { rows: number[][]; emptyReader: number };

declare global {
  interface Window {
    __wait: Record<string, number>;
    __seen: Seen;
  }
}

/** Work's Inbox (folder 1) has the even ids, Personal's (folder 21) the odd ones. */
const ids = [102, 103, 104, 105, 106, 107, 108, 109];

test.beforeEach(async ({ page }) => {
  await noAutoOpen(page);
  await pinClock(page);
  await page.addInitScript((list) => {
    localStorage.setItem("groupByConversation", "false");
    window.__wait = {};
    const now = Math.floor(Date.now() / 1000);
    let rows = list.map((id, i) => ({
      id,
      accountId: id % 2 === 0 ? 1 : 2,
      subject: `Message ${id}`,
      from: [{ name: `Sender ${id}`, email: `sender${id}@example.test` }],
      receivedAt: now - (i + 1) * 600,
      unread: false,
      flagged: false,
      preview: `Preview ${id}`,
    }));
    const folders: Record<number, [number, string, string | null][]> = {
      1: [[1, "Inbox", "inbox"], [6, "Projects", null], [7, "Archive", "archive"], [8, "Deleted Items", "trash"]],
      2: [[21, "Inbox", "inbox"], [24, "Receipts", null], [23, "Deleted Items", "trash"]],
    };
    // The answer is what the store holds when it is asked; it arrives later.
    const later = <T,>(method: string, value: T): T | Promise<T> => {
      const ms = window.__wait[method] ?? 0;
      return ms === 0 ? value : new Promise((done) => setTimeout(() => done(value), ms));
    };
    const out = (method: string) => async (id: unknown) => {
      await later(method, null);
      rows = rows.filter((r) => r.id !== id);
    };
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "minh@example.test", isDefault: true },
        { id: 2, name: "Personal", username: "minh@home.example.test", isDefault: false },
      ],
      listMailboxes: (account: unknown) =>
        later(
          `listMailboxes:${String(account)}`,
          (folders[account as number] ?? []).map(([id, name, role]) => ({ id, name, role, parentId: null, total: 0, unread: 0, listComplete: true })),
        ),
      listEmails: (folder: unknown, offset: unknown) =>
        offset === 0 ? rows.filter((r) => (r.accountId === 1 ? 1 : 21) === folder).map(({ accountId: _a, ...r }) => r) : [],
      listViewEmails: (_view: unknown, _accounts: unknown, offset: unknown) => later("listViewEmails", offset === 0 ? rows : []),
      deleteEmail: out("deleteEmail"),
      snoozeEmail: out("snoozeEmail"),
      moveEmail: out("moveEmail"),
      loadMessage: (id: unknown) => ({
        subject: `Message ${String(id)}`,
        from: [],
        to: [],
        cc: [],
        date: now,
        text: `Body ${String(id)}`,
        html: null,
        blockedRemote: 0,
        remotePolicy: "block",
        attachments: [],
      }),
    };
  }, ids);
  await page.goto("/");
  await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /All Inboxes/ }).first().click();
  await expect(page.locator("button.row")).toHaveCount(ids.length);
});

const reader = (page: Page) => page.getByRole("region", { name: "Reading pane" });
const wait = (page: Page, answers: Record<string, number>) => page.evaluate((a) => void (window.__wait = a), answers);
const synced = (page: Page, account: number) => page.evaluate((id) => window.__nomailerStub!.emit("onMailChanged", id), account);
const asked = (page: Page, method: string) =>
  page.evaluate((m) => (window.__nomailerStub?.calls as Recorded[]).filter((c) => c.method === m).map((c) => c.args[0]), method);

/** Records every state of the list the user could see, and each time the reading pane was empty. */
async function watch(page: Page) {
  await page.evaluate(() => {
    const seen: Seen = { rows: [], emptyReader: 0 };
    window.__seen = seen;
    const look = () => {
      const now = [...document.querySelectorAll("button.row")].map((r) => Number(r.id.replace("row-", "")));
      if (JSON.stringify(now) !== JSON.stringify(seen.rows.at(-1))) seen.rows.push(now);
      if (document.body.innerText.includes("Select a message to read it")) seen.emptyReader++;
    };
    look();
    new MutationObserver(look).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
}
const seen = (page: Page) => page.evaluate(() => window.__seen);

test("a folder list that arrives late does not replace the folders of the account now open", async ({ page }) => {
  await page.locator("#row-102").click();
  await expect(reader(page)).toContainText("Body 102");
  await wait(page, { "listMailboxes:1": 400 });
  await synced(page, 1);
  await page.locator("#row-103").click();
  await expect(reader(page)).toContainText("Body 103");
  await page.waitForTimeout(700);
  await page.getByRole("toolbar", { name: "Mail commands" }).getByRole("button", { name: "Move to" }).click();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: "Receipts" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Projects" })).toHaveCount(0);
});

test("messages deleted together leave the list at once while synced mail is announced", async ({ page }) => {
  await page.locator("#row-103").click();
  await page.locator("#row-104").click({ modifiers: ["Meta"] });
  await page.locator("#row-105").click({ modifiers: ["Meta"] });
  await expect(page.locator(".summary")).toBeVisible();
  const before = (await asked(page, "loadMessage")).length;
  await watch(page);
  await wait(page, { deleteEmail: 150 });
  await page.locator(".summary").getByRole("button", { name: "Delete" }).click();
  for (let i = 0; i < 5; i++) {
    await page.waitForTimeout(80);
    await synced(page, 1 + (i % 2));
  }
  await expect(reader(page)).toContainText("Body 106");
  await page.waitForTimeout(300);
  expect((await seen(page)).rows).toEqual([ids, [102, 106, 107, 108, 109]]);
  expect((await asked(page, "loadMessage")).slice(before)).toEqual([106]);
});

test("a list read before a delete and answered after it does not bring the message back", async ({ page }) => {
  await page.locator("#row-103").click();
  await expect(reader(page)).toContainText("Body 103");
  await watch(page);
  await wait(page, { listViewEmails: 500 });
  await synced(page, 1);
  await page.waitForTimeout(50);
  await wait(page, {});
  await page.getByRole("toolbar", { name: "Mail commands" }).getByRole("button", { name: "Delete" }).click();
  await expect(reader(page)).toContainText("Body 104");
  await page.waitForTimeout(700);
  expect((await seen(page)).rows).toEqual([ids, ids.filter((id) => id !== 103)]);
  await expect(page.locator("#row-104")).toHaveClass(/active/);
});

test("the reading pane goes from a deleted message to the next without being empty between", async ({ page }) => {
  await page.locator("#row-103").click();
  await expect(reader(page)).toContainText("Body 103");
  await watch(page);
  // The folder counts of every account are read after the list.
  await wait(page, { "listMailboxes:1": 200 });
  await page.getByRole("toolbar", { name: "Mail commands" }).getByRole("button", { name: "Delete" }).click();
  await expect(reader(page)).toContainText("Body 104");
  expect((await seen(page)).emptyReader).toBe(0);
});

test("a delete that fails part way shows what was deleted", async ({ page }) => {
  await page.evaluate(() => {
    const overrides = window.__nomailerStubOverrides as Record<string, (id: unknown) => unknown>;
    const remove = overrides.deleteEmail!;
    overrides.deleteEmail = (id) => {
      if (id === 105) throw new Error("The local mail store failed.");
      return remove(id);
    };
  });
  await page.locator("#row-103").click();
  await page.locator("#row-104").click({ modifiers: ["Meta"] });
  await page.locator("#row-105").click({ modifiers: ["Meta"] });
  await page.locator(".summary").getByRole("button", { name: "Delete" }).click();
  await expect(page.locator("button.row")).toHaveCount(ids.length - 2);
  await expect(page.locator("#row-105")).toBeVisible();
});

/** The texts of the notices shown from now on, in order. */
async function notices(page: Page) {
  await page.evaluate(() => {
    const texts: string[] = [];
    (window as unknown as { __toasts: string[] }).__toasts = texts;
    new MutationObserver(() => {
      for (const el of document.querySelectorAll(".toast")) {
        const text = (el as HTMLElement).innerText.split("\n")[0]!.trim();
        if (text && texts.at(-1) !== text) texts.push(text);
      }
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  return () => page.evaluate(() => (window as unknown as { __toasts: string[] }).__toasts);
}

const twice: { name: string; call: string; ids: number[]; act: (page: Page) => Promise<void> }[] = [
  {
    name: "snooze",
    call: "snoozeEmail",
    ids: [103],
    act: async (page) => {
      await page.locator("#row-103").click({ button: "right" });
      await page.getByRole("menuitem", { name: /^Snooze/ }).click();
      await page.getByRole("menuitem", { name: /Tomorrow/ }).first().click();
    },
  },
  {
    name: "delete",
    call: "deleteEmail",
    ids: [103],
    act: async (page) => {
      await page.locator("#row-103").click({ button: "right" });
      await page.getByRole("menuitem", { name: /^Delete/ }).click();
    },
  },
  {
    name: "delete of several",
    call: "deleteEmail",
    ids: [103, 104],
    act: async (page) => {
      await page.locator("#row-103").click();
      await page.locator("#row-104").click({ modifiers: ["Shift"] });
      await page.keyboard.press("Delete");
    },
  },
  {
    // Personal has no Archive folder: its message stays, which the notice says.
    name: "archive of several",
    call: "moveEmail",
    ids: [102],
    act: async (page) => {
      await page.locator("#row-102").click();
      await page.locator("#row-103").click({ modifiers: ["Shift"] });
      await page.locator("#row-103").click({ button: "right" });
      await page.getByRole("menuitem", { name: /^Archive/ }).click();
    },
  },
];
for (const { name, call, ids, act } of twice) {
  test(`a second ${name} of rows on their way out announces nothing`, async ({ page }) => {
    const shown = await notices(page);
    await wait(page, { [call]: 1500 });
    await act(page);
    await act(page);
    await page.waitForTimeout(100);
    // The first is still being stored: neither may have said it is done.
    expect(await shown()).toEqual([]);
    await expect(page.locator(`#row-${ids[0]}`)).toHaveCount(0, { timeout: 10_000 });
    await expect.poll(async () => (await shown()).length).toBe(1);
    expect(await asked(page, call)).toEqual(ids);
  });
}

test("a message opened while it is being deleted does not stay in the reading pane", async ({ page }) => {
  await page.locator("#row-107").click();
  await expect(reader(page)).toContainText("Body 107");
  await wait(page, { deleteEmail: 500 });
  await page.locator("#row-103").click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Delete/ }).click();
  await page.locator("#row-103").click();
  await expect(reader(page)).toContainText("Body 103");
  await expect(page.locator("#row-103")).toHaveCount(0);
  await expect(reader(page)).toContainText("Body 104");
  await expect(reader(page)).not.toContainText("Body 103");
});
