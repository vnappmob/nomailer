/**
 * Card ux-132 (D114): a message whose read state the user changes stays in
 * the Unread view, and in a list filtered by Unread or Read, until the user
 * leaves the list ("Read-state filter of the message list" in
 * docs/02-architecture.md). The stub is a small store: it answers the lists
 * as the shells do, `held` included, so that a row which was moved or deleted
 * is told apart from one that was only read.
 */
import { expect, test, type Page } from "@playwright/test";
import { noAutoOpen, pinClock } from "./helpers";

interface Mail {
  id: number;
  accountId: number;
  /** The folder; 0 once deleted for good. */
  box: number;
  thread: number;
  receivedAt: number;
  unread: boolean;
  pinned?: boolean;
}
interface World {
  mail: Mail[];
  now: number;
}
declare global {
  interface Window {
    __world: World;
  }
}

/** Work: Inbox 1, Projects 2, Deleted Items 3, Archive 4. Personal: Inbox 21, Deleted Items 23. */
async function open(page: Page, options: { grouped?: boolean; many?: number; pinned?: boolean } = {}) {
  await noAutoOpen(page);
  await pinClock(page);
  await page.addInitScript((o) => {
    localStorage.setItem("groupByConversation", String(!!o.grouped));
    const now = Math.floor(Date.now() / 1000);
    const mail: Mail[] = [];
    const add = (id: number, box: number, minutes: number, unread: boolean, thread = id) =>
      mail.push({ id, accountId: box > 20 ? 2 : 1, box, thread, receivedAt: now - minutes * 60, unread, pinned: !!o.pinned && id === 105 });
    if (o.many) for (let i = 0; i < o.many; i++) add(1000 + i, 1, i, true);
    else {
      // The Inbox: 100 to 107, every one unread but 103 and 106.
      for (let i = 0; i < 8; i++) add(100 + i, 1, 10 + i * 10, i !== 3 && i !== 6);
      // An older unread message in the conversation of 104, and one long ago.
      if (o.grouped) add(90, 1, 200, true, 104);
      add(108, 1, 3 * 24 * 60, true);
      add(201, 21, 15, true);
      add(202, 21, 35, true);
    }
    const world: World = { mail, now };
    window.__world = world;

    const row = (m: Mail) => ({
      id: m.id,
      subject: `Subject ${m.id}`,
      from: [{ name: `Sender ${m.id}`, email: "sender@example.test" }],
      receivedAt: m.receivedAt,
      unread: m.unread,
      flagged: false,
      pinned: m.pinned,
      preview: "",
    });
    type Sort = { read?: string; held?: number[] } | null | undefined;
    const pass = (read: string | undefined, held: number[] | undefined, m: Mail) =>
      read === "unread" ? m.unread || !!held?.includes(m.id) : read === "read" ? !m.unread || !!held?.includes(m.id) : true;
    const newest = (a: Mail, b: Mail) => Number(!!b.pinned) - Number(!!a.pinned) || b.receivedAt - a.receivedAt || b.id - a.id;
    const page = <T,>(list: T[], offset: unknown, limit: unknown) => list.slice(Number(offset), Number(offset) + Math.min(Number(limit), 500));
    const conversations = (boxes: number[], sort: Sort) => {
      const inside = world.mail.filter((m) => boxes.includes(m.box)).sort(newest);
      const threads = [...new Set(inside.map((m) => m.thread))].map((t) => inside.filter((m) => m.thread === t));
      return threads
        .filter((all) => {
          const unread = all.some((m) => m.unread);
          const kept = all.some((m) => sort?.held?.includes(m.id));
          return sort?.read === "unread" ? unread || kept : sort?.read === "read" ? !unread || kept : true;
        })
        .map((all) => ({ ...row(all[0]!), accountId: all[0]!.accountId, count: all.length, unreadCount: all.filter((m) => m.unread).length }));
    };
    const box = (id: number, name: string, role: string | null) => () => {
      const inside = world.mail.filter((m) => m.box === id);
      return { id, name, role, parentId: null, total: inside.length, unread: inside.filter((m) => m.unread).length, listComplete: true };
    };
    const work = [box(1, "Inbox", "inbox"), box(2, "Projects", null), box(3, "Deleted Items", "trash"), box(4, "Archive", "archive")];
    const personal = [box(21, "Inbox", "inbox"), box(23, "Deleted Items", "trash")];
    const put = (id: unknown, to: number) => {
      const m = world.mail.find((x) => x.id === Number(id));
      if (m) m.box = to;
    };
    const message = (id: unknown) => ({
      subject: `Subject ${id}`,
      from: [{ name: `Sender ${id}`, email: "sender@example.test" }],
      to: [{ name: "Pilot", email: "pilot@example.test" }],
      cc: [],
      date: now,
      text: `Body of ${id}`,
      html: null,
      blockedRemote: 0,
      remotePolicy: "ask",
      attachments: [],
    });
    window.__nomailerStubOverrides = {
      listAccounts: [
        { id: 1, name: "Work", username: "pilot@example.test", isDefault: true },
        { id: 2, name: "Personal", username: "pilot@home.example.test", isDefault: false },
      ],
      listMailboxes: (account: unknown) => (account === 1 ? work : personal).map((b) => b()),
      listEmails: (id: unknown, offset: unknown, limit: unknown, sort: Sort) =>
        page(world.mail.filter((m) => m.box === id && pass(sort?.read, sort?.held, m)).sort(newest).map(row), offset, limit),
      listConversations: (id: unknown, offset: unknown, limit: unknown, read: string, sort: Sort) =>
        page(conversations([Number(id)], { ...sort, read }), offset, limit),
      listViewEmails: (view: unknown, accounts: unknown, offset: unknown, limit: unknown, sort: Sort) =>
        page(
          world.mail
            .filter((m) => (accounts as number[]).includes(m.accountId) && ![0, 3, 23].includes(m.box))
            .filter((m) => (view === "unread" ? pass("unread", sort?.held, m) : [1, 21].includes(m.box) && pass(sort?.read, sort?.held, m)))
            .sort((a, b) => b.receivedAt - a.receivedAt)
            .map((m) => ({ ...row(m), accountId: m.accountId, mailboxIds: [m.box] })),
          offset,
          limit,
        ),
      listViewConversations: (_accounts: unknown, offset: unknown, limit: unknown, read: string, sort: Sort) =>
        page(conversations([1, 21], { ...sort, read }), offset, limit),
      listConversation: (id: unknown) => {
        const thread = world.mail.find((m) => m.id === Number(id))?.thread;
        return world.mail.filter((m) => m.thread === thread && m.box !== 0).sort((a, b) => a.receivedAt - b.receivedAt).map(row);
      },
      setRead: (id: unknown, read: unknown) => {
        const m = world.mail.find((x) => x.id === Number(id));
        if (m) m.unread = !read;
      },
      markMailboxRead: (id: unknown) => {
        for (const m of world.mail) if (m.box === id) m.unread = false;
      },
      deleteEmail: (id: unknown) => put(id, 3),
      deleteConversation: (id: unknown, box: unknown) => {
        const thread = world.mail.find((m) => m.id === Number(id))?.thread;
        for (const m of world.mail) if (m.thread === thread && m.box === box) m.box = 3;
      },
      searchLocal: (_account: unknown, _text: unknown, filters: { unread?: boolean; held?: number[] } | null) =>
        world.mail.filter((m) => m.accountId === 1 && m.box === 1 && pass(filters?.unread ? "unread" : undefined, filters?.held, m)).sort(newest).map(row),
      searchServer: [],
      loadMessage: message,
    };
  }, options);
  await page.goto("/");
  await expect(page.locator("button.row").first()).toBeVisible();
}

const list = (page: Page) => page.getByRole("region", { name: "Messages" });
const rows = (page: Page) => list(page).locator("button.row");
const ids = (page: Page) => rows(page).evaluateAll((all) => all.map((r) => Number(r.id.replace("row-", ""))));
const row = (page: Page, id: number) => page.locator(`#row-${id}`);
const folders = (page: Page) => page.getByRole("navigation", { name: "Mailboxes" });

async function choose(page: Page, name: "All" | "Unread" | "Read") {
  await list(page).getByRole("button", { name: /^Filter/ }).click();
  await page.getByRole("menuitemradio", { name, exact: true }).click();
}

const openView = (page: Page) => folders(page).getByRole("list", { name: "All accounts" }).getByRole("button", { name: /Unread/ }).click();

async function read(page: Page, id: number) {
  await row(page, id).click();
  await expect(page.getByText(`Body of ${id}`).first()).toBeVisible();
  await expect(row(page, id)).not.toHaveClass(/unread/);
}

/** What another device, or the server, did; a background sync then tells the window. */
async function elsewhere(page: Page, work: (world: World) => void, account = 1) {
  await page.evaluate(`(${work.toString()})(window.__world)`);
  await page.evaluate((a) => window.__nomailerStub!.emit("onMailChanged", a), account);
  await page.waitForTimeout(150);
}

/** The lists the rule covers, each with the ids it shows at first. */
const LISTS = [
  { name: "the Unread view", grouped: false, view: true, ids: [100, 201, 101, 102, 202, 104, 105, 107, 108] },
  { name: "the Unread view with conversations on", grouped: true, view: true, ids: [100, 201, 101, 102, 202, 104, 105, 107, 90, 108] },
  { name: "a folder filtered by Unread", grouped: false, view: false, ids: [100, 101, 102, 104, 105, 107, 108] },
  { name: "a folder filtered by Unread with conversations on", grouped: true, view: false, ids: [100, 101, 102, 104, 105, 107, 108] },
];

for (const l of LISTS) {
  const start = async (page: Page) => {
    await open(page, { grouped: l.grouped });
    if (l.view) await openView(page);
    else await choose(page, "Unread");
    await expect.poll(() => ids(page)).toEqual(l.ids);
  };

  test(`${l.name}: messages read in a row all stay where they are`, async ({ page }) => {
    await start(page);
    for (const id of [101, 102, 104]) await read(page, id);
    await page.waitForTimeout(150);
    expect(await ids(page)).toEqual(l.ids);
    for (const id of [101, 102]) await expect(row(page, id)).not.toHaveClass(/unread/);
    await expect(row(page, 105)).toHaveClass(/unread/);
    // The counts drop at once: 100, 105, 107 and 108 are left, and in Messages view the older one of 104.
    const left = await page.evaluate(() => window.__world.mail.filter((m) => m.box === 1 && m.unread).length);
    await expect(folders(page).getByRole("button", { name: new RegExp(`^Inbox.*\\b${left}\\b`) }).first()).toBeVisible();
  });

  test(`${l.name}: a background sync and new mail keep the rows held in their place`, async ({ page }) => {
    await start(page);
    await read(page, 101);
    await read(page, 104);
    await elsewhere(page, () => undefined);
    expect(await ids(page)).toEqual(l.ids);
    await elsewhere(page, (w) => {
      w.mail.push({ id: 300, accountId: 1, box: 1, thread: 300, receivedAt: w.now + 60, unread: true });
      // Read on another device, not here: it leaves.
      w.mail.find((m) => m.id === 102)!.unread = false;
    });
    expect(await ids(page)).toEqual([300, ...l.ids.filter((id) => id !== 102)]);
    await expect(row(page, 101)).not.toHaveClass(/unread/);
  });

  test(`${l.name}: a held message another device deletes or moves leaves`, async ({ page }) => {
    await start(page);
    for (const id of [100, 101, 105]) await read(page, id);
    await elsewhere(page, (w) => {
      w.mail.find((m) => m.id === 100)!.box = 0;
      w.mail.find((m) => m.id === 101)!.box = 2;
    });
    expect(await ids(page)).toEqual(l.ids.filter((id) => id !== 100 && id !== 101));
    await elsewhere(page, () => undefined);
    expect(await ids(page)).toEqual(l.ids.filter((id) => id !== 100 && id !== 101));
  });

  test(`${l.name}: a held message the user deletes leaves`, async ({ page }) => {
    await start(page);
    await read(page, 101);
    await read(page, 102);
    await page.keyboard.press("Delete");
    await expect(row(page, 102)).toHaveCount(0);
    await page.waitForTimeout(150);
    expect(await ids(page)).toEqual(l.ids.filter((id) => id !== 102));
  });

  test(`${l.name}: Sync, and leaving the list, give an unread-only list again`, async ({ page }) => {
    await start(page);
    await read(page, 101);
    // 104 is a conversation of two where they are grouped.
    await read(page, 104);
    await page.keyboard.press("F9");
    // The open message stays, in the list and in the reading pane.
    await expect.poll(() => ids(page)).toEqual(l.ids.filter((id) => id !== 101));
    await page.waitForTimeout(150);
    expect(await ids(page)).toEqual(l.ids.filter((id) => id !== 101));
    await expect(row(page, 104)).not.toHaveClass(/unread/);
    await expect(page.getByText("Body of 104").first()).toBeVisible();
    // Another Sync releases it once it is no longer the open one.
    await read(page, 102);
    await page.keyboard.press("F9");
    await expect.poll(() => ids(page)).toEqual(l.ids.filter((id) => id !== 101 && id !== 104));
    await expect(page.getByText("Body of 102").first()).toBeVisible();
    await folders(page).getByRole("button", { name: /Projects/ }).first().click();
    await expect(rows(page)).toHaveCount(0);
    if (l.view) await openView(page);
    else {
      await folders(page).getByRole("button", { name: /^Inbox/ }).first().click();
      await choose(page, "Unread");
    }
    await expect.poll(() => ids(page)).toEqual(l.ids.filter((id) => ![101, 102, 104].includes(id)));
  });

  test(`${l.name}: a held message marked unread again is an ordinary one`, async ({ page }) => {
    await start(page);
    await read(page, 101);
    await row(page, 101).click({ button: "right" });
    await page.getByRole("menuitem", { name: /Mark as unread/ }).click();
    await expect(row(page, 101)).toHaveClass(/unread/);
    expect(await ids(page)).toEqual(l.ids);
    // Read on another device it leaves, as any other.
    await elsewhere(page, (w) => void (w.mail.find((m) => m.id === 101)!.unread = false));
    expect(await ids(page)).toEqual(l.ids.filter((id) => id !== 101));
  });
}

for (const grouped of [false, true]) {
  test(`Mark all as read clears the list with the rows held, conversations ${grouped ? "on" : "off"}`, async ({ page }) => {
    await open(page, { grouped });
    await choose(page, "Unread");
    await read(page, 101);
    await folders(page).getByRole("button", { name: /^Inbox/ }).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: /Mark all as read/ }).click();
    await expect(list(page).getByRole("heading", { name: "No unread messages" })).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
  });

  test(`under Read a message marked unread stays, conversations ${grouped ? "on" : "off"}`, async ({ page }) => {
    await open(page, { grouped });
    await choose(page, "Read");
    await expect.poll(() => ids(page)).toEqual([103, 106]);
    await row(page, 103).click({ button: "right" });
    await page.getByRole("menuitem", { name: /Mark as unread/ }).click();
    await expect(row(page, 103)).toHaveClass(/unread/);
    await row(page, 106).click();
    await elsewhere(page, () => undefined);
    expect(await ids(page)).toEqual([103, 106]);
    await page.keyboard.press("F9");
    await expect.poll(() => ids(page)).toEqual([106]);
  });

  test(`pinned rows and date groups stay with rows held, conversations ${grouped ? "on" : "off"}`, async ({ page }) => {
    await open(page, { grouped, pinned: true });
    await choose(page, "Unread");
    await expect.poll(() => ids(page)).toEqual([105, 100, 101, 102, 104, 107, 108]);
    const groups = await list(page).getByRole("heading").allTextContents();
    await read(page, 105);
    await read(page, 108);
    await elsewhere(page, () => undefined);
    expect(await ids(page)).toEqual([105, 100, 101, 102, 104, 107, 108]);
    expect(await list(page).getByRole("heading").allTextContents()).toEqual(groups);
  });
}

test("Sync keeps the selected conversations, also one whose newest message was read before", async ({ page }) => {
  await open(page, { grouped: true });
  await page.evaluate(() => void (window.__world.mail.find((m) => m.id === 104)!.unread = false));
  await choose(page, "Unread");
  await read(page, 100);
  await row(page, 104).click();
  await expect.poll(() => page.evaluate(() => window.__world.mail.find((m) => m.id === 90)!.unread)).toBe(false);
  await row(page, 102).click({ modifiers: ["ControlOrMeta"] });
  await page.keyboard.press("F9");
  await expect.poll(() => ids(page)).toEqual([101, 102, 104, 105, 107, 108]);
  await page.waitForTimeout(150);
  expect(await ids(page)).toEqual([101, 102, 104, 105, 107, 108]);
});

test("a conversation read message by message stays, with nothing unread in it", async ({ page }) => {
  await open(page, { grouped: true });
  await choose(page, "Unread");
  await read(page, 104);
  await elsewhere(page, () => undefined);
  await expect(row(page, 104)).toBeVisible();
  expect(await page.evaluate(() => window.__world.mail.filter((m) => m.thread === 104 && m.unread).length)).toBe(0);
  // A reply that arrives makes the conversation unread, once and on top.
  await elsewhere(page, (w) => void w.mail.push({ id: 301, accountId: 1, box: 1, thread: 104, receivedAt: w.now + 60, unread: true }));
  expect(await ids(page)).toEqual([301, 100, 101, 102, 105, 107, 108]);
});

test("Unread Mail of one account holds what is read in it", async ({ page }) => {
  await open(page);
  await page.getByRole("group", { name: "Accounts" }).getByRole("button").first().click();
  await folders(page).getByRole("button", { name: /Unread Mail/ }).first().click();
  await expect.poll(() => ids(page)).toEqual([100, 101, 102, 104, 105, 107, 108]);
  await read(page, 100);
  await read(page, 102);
  await elsewhere(page, (w) => void (w.mail.find((m) => m.id === 100)!.box = 4));
  expect(await ids(page)).toEqual([101, 102, 104, 105, 107, 108]);
});

for (const view of [false, true]) {
  test(`${view ? "the Unread view" : "a folder"} pages to its end with rows held, none twice and none left out`, async ({ page }) => {
    await open(page, { many: 700 });
    if (view) await openView(page);
    else await choose(page, "Unread");
    await expect(row(page, 1000)).toBeVisible();
    for (const id of [1001, 1002, 1003]) await read(page, id);
    const size = () => page.evaluate(() => Number(document.querySelector("#pane-list .viewport li[aria-setsize]")?.getAttribute("aria-setsize") ?? 0));
    await expect
      .poll(async () => {
        await page.evaluate(() => void (document.querySelector("#pane-list .viewport")!.scrollTop = 1e9));
        return size();
      }, { intervals: [30] })
      .toBeGreaterThanOrEqual(700);
    await elsewhere(page, () => undefined);
    expect(await size()).toBe(700);
    await page.evaluate(() => void (document.querySelector("#pane-list .viewport")!.scrollTop = 0));
    await expect(row(page, 1002)).toBeVisible();
    expect((await ids(page)).slice(0, 5)).toEqual([1000, 1001, 1002, 1003, 1004]);
  });
}

test("the Unread toggle of a search holds what is read in the results", async ({ page }) => {
  await open(page);
  await page.getByRole("searchbox").first().fill("subject");
  await page.keyboard.press("Enter");
  await expect(rows(page)).toHaveCount(9);
  await page.getByRole("group", { name: "Search filters" }).getByRole("button", { name: "Unread" }).click();
  await expect.poll(() => ids(page)).toEqual([100, 101, 102, 104, 105, 107, 108]);
  await read(page, 101);
  await read(page, 104);
  await elsewhere(page, () => undefined);
  expect(await ids(page)).toEqual([100, 101, 102, 104, 105, 107, 108]);
  await page.keyboard.press("F9");
  // 104 is open.
  await expect.poll(() => ids(page)).toEqual([100, 102, 104, 105, 107, 108]);
});
