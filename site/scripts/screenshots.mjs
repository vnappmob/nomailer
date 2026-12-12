// Screenshots of the app for the website, taken from the UI with the stub bridge (synthetic data
// only: `example.test` addresses, invented subjects), in Playwright's WebKit, light and dark.
//
// Needs `npm --prefix ui ci` and, once per machine, `npx --prefix ui playwright install webkit`.
// Run from the repository root:
//
//   node site/scripts/screenshots.mjs
//
// It starts the UI's Vite server in the e2e mode on port 5198 (`NOMAILER_SHOTS_PORT` changes it;
// 5173 belongs to the desktop app's development server, 5199 to the e2e tests) and writes
// PNG files to site/public/screenshots/.
import { spawn } from "node:child_process";
import { mkdir, readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const ui = join(root, "ui");
const out = join(root, "site", "public", "screenshots");
const port = process.env.NOMAILER_SHOTS_PORT ?? "5198";
const base = `http://localhost:${port}`;
// The title bar shows the version of the app, so the shots follow the repository's.
const VERSION = JSON.parse(await readFile(join(root, "package.json"), "utf8")).version;

// Playwright is a dependency of the UI, not of the site.
const { webkit } = createRequire(join(ui, "package.json"))("@playwright/test");

async function waitForServer(url, ms = 60_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // Not up yet.
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  throw new Error(`The UI server did not start on ${url}`);
}

// The stub's own data is made for tests; the scenes give it a fuller synthetic day through the stub's
// override hook (`window.__nomailerStubOverrides`, see ui/src/bridge/stub.ts): three accounts in
// All Inboxes, a plain letter in the reading pane, a working week in the calendar.
const LETTER = [
  "<p>Hi all,</p>",
  "<p>The agenda for next week's planning session is attached. Three things to settle:</p>",
  "<ol><li>Which projects carry over into the new quarter</li>",
  "<li>The budget for the warehouse move</li>",
  "<li>Who leads the customer survey</li></ol>",
  "<p>Please add your notes to the agenda before Thursday, so we can keep the meeting to an hour.</p>",
  "<p>Thanks,<br>Avery</p>",
].join("");

/** Runs in the page before it loads: several accounts with mail, as the shell would list them. */
function mailDay({ letter, VERSION }) {
  const now = Math.floor(Date.now() / 1000);
  const H = 3600;
  const style =
    ':where(body){margin:24px 28px;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;' +
    "font-size:14px;line-height:1.55;color:#13201e;overflow-wrap:break-word}";
  const html = (body) =>
    '<!doctype html><html><head><meta charset="utf-8">' +
    "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">" +
    `<style>${style}</style></head><body>${body}</body></html>`;
  const person = (name, domain = "example.test") => ({
    name,
    email: `${name.split(" ")[0].toLowerCase()}@${domain}`,
  });
  // [id, account, folder, subject, sender, hours ago, preview, extra]
  const rows = [
    [201, 1, 1, "Quarterly planning notes", person("Avery Example"), 1, "The agenda for next week's planning session is attached.", { unread: true, hasAttachment: true, importance: "high", categories: ["project x"] }],
    [202, 1, 1, "Office move: keys and parking", person("Facilities Team"), 30, "Collect your new key card from reception on Monday.", { pinned: true }],
    [203, 2, 21, "Photos from the weekend", person("Jordan Sample", "home.example.test"), 2, "A few of the best ones, the rest are in the shared album.", { unread: true, hasAttachment: true }],
    [204, 1, 1, "Re: Customer survey questions", person("Casey Sample"), 3, "I trimmed it to twelve questions; the last two are optional.", { unread: true, categories: ["customers"] }],
    [205, 3, 31, "New order 1182", { name: "Harbor Orders", email: "orders@shop.example.test" }, 4, "A new order is waiting: two items, standard delivery.", { unread: true }],
    [206, 1, 1, "Contract draft v2", person("Blake Example"), 6, "Changes are marked in the attached copy. Can you review by Friday?", { flagged: true, due: new Date(Date.now() + 86_400_000).toISOString().slice(0, 10), hasAttachment: true }],
    [207, 2, 21, "Your monthly statement is ready", { name: "Example Bank", email: "statements@bank.example.test" }, 9, "Your statement for November can now be viewed online.", {}],
    [208, 1, 1, "Build report", { name: null, email: "builds@example.test" }, 20, "All checks passed.", { importance: "low" }],
    [209, 3, 31, "Supplier price list 2027", person("Robin Example"), 26, "Prices for next year, valid from January.", { hasAttachment: true }],
    [210, 1, 1, "Lunch on Friday", person("Blake Example"), 28, "Shall we meet at noon?", { flagged: true }],
    [211, 2, 21, "Book club: next title", person("Sam Example", "home.example.test"), 50, "We picked the next one, see you on the 14th.", {}],
  ].map(([id, accountId, folder, subject, from, hours, preview, extra]) => ({
    id,
    accountId,
    folder,
    subject,
    from: [from],
    receivedAt: now - hours * H,
    unread: false,
    flagged: false,
    preview,
    ...extra,
  }));
  const folders = {
    1: [[1, "Inbox", "inbox"], [2, "Drafts", "drafts"], [3, "Sent", "sent"], [4, "Archive", "archive"], [6, "Projects", null], [5, "Deleted Items", "trash"]],
    2: [[21, "Inbox", "inbox"], [22, "Sent", "sent"], [24, "Receipts", null], [23, "Deleted Items", "trash"]],
    3: [[31, "Inbox", "inbox"], [32, "Sent", "sent"], [33, "Deleted Items", "trash"]],
  };
  const roleOf = (folder) => Object.values(folders).flat().find((f) => f[0] === folder)?.[2] ?? null;
  const inView = (view, r) =>
    view === "inboxes" ? roleOf(r.folder) === "inbox" : view === "unread" ? r.unread : r.flagged;
  const listed = ({ folder: _f, ...r }) => r;
  const order = (a, b) => Number(b.pinned === true) - Number(a.pinned === true) || b.receivedAt - a.receivedAt;
  window.__nomailerStubOverrides = {
    getUpdateState: { version: VERSION, channel: "stable", channels: ["stable"], configured: false },
    listAccounts: [
      { id: 1, name: "Work", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true, colour: 1 },
      { id: 2, name: "Personal", username: "pilot@home.example.test", isDefault: false, calendar: false, contacts: false, colour: 4 },
      { id: 3, name: "Shop", username: "hello@shop.example.test", isDefault: false, calendar: false, contacts: false, colour: 6 },
    ],
    listMailboxes: (accountId) =>
      (folders[accountId] ?? []).map(([id, name, role]) => ({
        id,
        name,
        role,
        parentId: null,
        total: rows.filter((r) => r.folder === id).length,
        unread: rows.filter((r) => r.folder === id && r.unread).length,
        listComplete: true,
      })),
    listEmails: (folder, offset) =>
      offset === 0 ? rows.filter((r) => r.folder === folder).sort(order).map(({ accountId: _a, ...r }) => listed(r)) : [],
    listViewEmails: (view, accountIds, offset, limit) =>
      rows
        .filter((r) => accountIds.includes(r.accountId) && inView(view, r))
        .sort(order)
        .slice(offset, offset + limit)
        .map(listed),
    listViewConversations: (accountIds, offset, limit) =>
      rows
        .filter((r) => accountIds.includes(r.accountId) && inView("inboxes", r))
        .sort(order)
        .slice(offset, offset + limit)
        .map((r) => ({ ...listed(r), count: 1, unreadCount: r.unread ? 1 : 0 })),
    loadMessage: (id) => {
      const r = rows.find((x) => x.id === id) ?? rows[0];
      return {
        subject: r.subject,
        from: r.from,
        to: [{ name: "Pilot", email: "pilot@example.test" }],
        cc: [],
        date: r.receivedAt,
        text: r.preview,
        html: html(r.id === 201 ? letter : `<p>${r.preview}</p>`),
        blockedRemote: 0,
        remotePolicy: "ask",
        attachments: r.id === 201 ? [{ index: 0, name: "Planning agenda.pdf", contentType: "application/pdf", size: 184320, inline: false, shownInBody: false }] : [],
        importance: r.importance,
      };
    },
  };
}

/** Runs in the page before it loads: a working week of synthetic events in two calendars and a subscription. */
function calendarWeek({ VERSION }) {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  // The Monday of the work week the calendar opens on: this week's, or next week's on a Saturday or
  // Sunday, as the app does, so the week is full whatever day the shots are taken.
  const back = (day.getDay() + 6) % 7;
  const monday = day.getTime() + (back >= 5 ? 7 - back : -back) * 86_400_000;
  const H = 3_600_000;
  let n = 0;
  const ev = (d, from, to, title, location, calendar, extra = {}) => ({
    eventId: 500 + ++n,
    recurrenceId: null,
    start: monday + d * 86_400_000 + from * H,
    end: monday + d * 86_400_000 + to * H,
    allDay: false,
    title,
    location,
    calendarIds: [calendar],
    recurring: false,
    myStatus: null,
    status: null,
    pending: false,
    ...extra,
  });
  const occurrences = [
    ...[0, 1, 2, 3, 4].map((d) => ev(d, 9, 9.25, "Stand-up", "Room 2", 1, { recurring: true, recurrenceId: `r${d}` })),
    ev(0, 10, 11.5, "Quarterly planning", "Room 1", 1, { myStatus: "accepted" }),
    ev(0, 14, 15, "Supplier call", "Phone", 1),
    ev(1, 11, 12, "Customer survey review", "Room 3", 1, { myStatus: "needs-action" }),
    ev(1, 13, 14, "Lunch with Blake", "Cafe", 2),
    ev(2, 10, 12, "Warehouse walk-through", "Warehouse", 1),
    ev(2, 15, 16, "Budget sign-off", "Room 1", 1, { myStatus: "tentative" }),
    ev(3, 13, 15, "Workshop: new tools", "Training room", 1),
    ev(3, 17, 18, "Dentist", "", 2),
    ev(4, 11, 12, "Contract review", "Room 2", 1),
    ev(4, 16, 17, "Team drinks", "Roof terrace", 1),
    { ...ev(4, 0, 24, "Company holiday", "", 3), allDay: true },
  ];
  const cal = (id, name, color, extra = {}) => ({
    id,
    name,
    isDefault: id === 1,
    isVisible: true,
    mayWrite: id !== 3,
    mayDelete: id !== 3,
    color,
    colorPending: false,
    canSchedule: id === 1,
    ...extra,
  });
  window.__nomailerStubOverrides = {
    getUpdateState: { version: VERSION, channel: "stable", channels: ["stable"], configured: false },
    listAccounts: [
      { id: 1, name: "Work", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true, colour: 1 },
    ],
    "calendar.listCalendars": [cal(1, "Calendar", null), cal(2, "Personal", "#c2410c"), cal(3, "Team Holidays", "#7c3aed")],
    "calendar.listOccurrences": occurrences,
  };
}

/** The scenes: each opens a view of the app and leaves it ready to capture. */
const scenes = {
  async mail(page) {
    await page.addInitScript(mailDay, { letter: LETTER, VERSION });
    await page.goto(base);
    await page.getByRole("navigation", { name: "Mailboxes" }).getByRole("button", { name: /All Inboxes/ }).click();
    await page.getByRole("region", { name: "Messages" }).getByText("Quarterly planning notes").first().click();
    await page.getByText("Quarterly planning notes").last().waitFor();
  },
  async calendar(page) {
    await page.addInitScript(calendarWeek, { VERSION });
    await page.goto(base);
    await page.getByRole("button", { name: "Calendar" }).first().click();
    await page.keyboard.press("Control+Alt+2");
  },
  async contacts(page) {
    await page.addInitScript(({ VERSION }) => {
      window.__nomailerStubOverrides = {
        getUpdateState: { version: VERSION, channel: "stable", channels: ["stable"], configured: false },
      };
    }, { VERSION });
    await page.goto(base);
    await page.getByRole("button", { name: "Contacts" }).first().click();
    await page.getByText("Avery Example").first().click();
  },
};

const server = spawn("npx", ["vite", "--mode", "e2e", "--port", port, "--strictPort"], {
  cwd: ui,
  stdio: "ignore",
});
try {
  await waitForServer(base);
  await mkdir(out, { recursive: true });
  const browser = await webkit.launch();
  for (const scheme of ["light", "dark"]) {
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      deviceScaleFactor: 2,
      colorScheme: scheme,
      // A neutral zone, so the calendar does not show the machine's own.
      timezoneId: "UTC",
    });
    for (const [name, open] of Object.entries(scenes)) {
      const page = await context.newPage();
      await open(page);
      // No hover highlight in the picture; let fonts, frames and transitions settle.
      await page.mouse.move(0, 799);
      await page.evaluate(() => document.activeElement instanceof HTMLElement && document.activeElement.blur());
      await page.waitForTimeout(800);
      const file = join(out, `${name}-${scheme}.png`);
      await page.screenshot({ path: file });
      console.log(file);
      await page.close();
    }
    await context.close();
  }
  await browser.close();
} finally {
  server.kill();
}
