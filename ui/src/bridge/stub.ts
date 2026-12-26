/**
 * Stub bridge for the UI end-to-end tests (card qa-01; "Test automation"
 * in docs/02-architecture.md). It is bundled only by `vite --mode e2e`.
 *
 * Every call is recorded in `window.__nomailerStub.calls` and answered from
 * the synthetic data below. A test changes an answer before the page loads
 * by defining `window.__nomailerStubOverrides` in an init script, keyed by
 * method name (`"calendar.listCalendars"` for the calendar bridge); a value
 * that is a function is called with the method's arguments. Subscriptions
 * (`on…` methods) keep their handlers; `window.__nomailerStub.emit(name,
 * payload)` calls them.
 *
 * All data is synthetic: `example.test` addresses, invented subjects.
 */
import type { CalendarInfo, Occurrence } from "./calendar";
import { toBridgeError } from "./errors";
import type {
  Account,
  AccountSettingsForm,
  RepairReport,
  ConnectionSettings,
  ServerCheck,
  SettingsTestReport,
  CategoryDef,
  DateContext,
  FollowUpTarget,
  AddressBook,
  Contact,
  ContactRow,
  CoreBridge,
  Template,
  TemplateInput,
  Draft,
  EmailRow,
  Identity,
  Mailbox,
  Message,
} from "./types";

interface Call {
  method: string;
  args: unknown[];
}

interface StubState {
  calls: Call[];
  emit(method: string, payload?: unknown): void;
  /** Handlers held by subscriptions, for the memory soak (card perf-11): it must not grow with visits. */
  listenerCount(): number;
}

type Answer = unknown;

declare global {
  interface Window {
    __nomailerStub?: StubState;
    __nomailerStubOverrides?: Record<string, Answer>;
    /** Values of properties of the bridge by their path (`"calendar.scheduling"`), set before the page loads. */
    __nomailerStubProps?: Record<string, unknown>;
    /**
     * A synthetic conversation of `size` messages (ids from 9001, oldest
     * first; `unread` lists indexes) shown as the first Inbox row; bodies of
     * different lengths. For the conversation view's tests (ux-03).
     */
    __nomailerStubConversation?: {
      size: number;
      unread?: number[];
      /** File names attached to the message at each position (a synthetic conversation). */
      attachments?: Record<number, string[]>;
    };
    /**
     * The HTML body of every message the stub opens that is not part of the
     * synthetic conversation, wrapped in the stub's frame document. For the
     * reading pane's layout tests (ux-75).
     */
    __nomailerStubBody?: string;
    /**
     * The sensitivity of every message the stub opens that is not part of
     * the synthetic conversation (card ux-97); a reply starts with it.
     */
    __nomailerStubSensitivity?: "personal" | "private" | "confidential";
  }
}

const HOUR = 3600;
const now = Math.floor(Date.now() / 1000);
const today = Math.floor(new Date(new Date().setHours(0, 0, 0, 0)).getTime() / 1000);

const accounts: Account[] = [
  { id: 1, name: "Test account", username: "pilot@example.test", isDefault: true, calendar: true, contacts: true },
];

const mailboxes: Mailbox[] = [
  { id: 1, name: "Inbox", role: "inbox", parentId: null, total: 3, unread: 1, listComplete: true },
  { id: 2, name: "Drafts", role: "drafts", parentId: null, total: 1, unread: 0, listComplete: true },
  { id: 3, name: "Sent", role: "sent", parentId: null, total: 2, unread: 0, listComplete: true },
  { id: 4, name: "Archive", role: "archive", parentId: null, total: 0, unread: 0, listComplete: true },
  { id: 5, name: "Trash", role: "trash", parentId: null, total: 0, unread: 0, listComplete: true },
  { id: 6, name: "Projects", role: null, parentId: null, total: 0, unread: 0, listComplete: true },
];

const inbox: EmailRow[] = [
  {
    id: 11,
    subject: "Quarterly planning notes",
    from: [{ name: "Avery Example", email: "avery@example.test" }],
    receivedAt: now - HOUR,
    unread: true,
    flagged: false,
    preview: "The agenda for next week is attached.",
    hasAttachment: true,
    importance: "high",
  },
  {
    id: 12,
    subject: "Lunch on Friday",
    from: [{ name: "Blake Example", email: "blake@example.test" }],
    receivedAt: now - 5 * HOUR,
    unread: false,
    flagged: true,
    preview: "Shall we meet at noon?",
  },
  {
    id: 13,
    subject: "Build report",
    from: [{ name: null, email: "builds@example.test" }],
    receivedAt: now - 30 * HOUR,
    unread: false,
    flagged: false,
    preview: "All checks passed.",
    importance: "low",
  },
];

const pilot = { name: "Pilot", email: "pilot@example.test" };

/** Sent Items and Drafts (cards ux-15, ux-18): rows name their recipients. */
const sent: EmailRow[] = [
  {
    id: 31,
    subject: "Warehouse move: budget",
    from: [pilot],
    to: [
      { name: "Avery Example", email: "avery@example.test" },
      { name: "Blake Example", email: "blake@example.test" },
      { name: null, email: "casey@example.test" },
      { name: "Drew Sample", email: "drew@example.test" },
    ],
    receivedAt: now - 2 * HOUR,
    unread: false,
    flagged: false,
    preview: "The budget sheet is attached.",
    hasAttachment: true,
    inSentOrDrafts: true,
  },
  {
    id: 32,
    subject: "Re: Lunch on Friday",
    from: [pilot],
    to: [{ name: "Blake Example", email: "blake@example.test" }],
    receivedAt: now - 4 * HOUR,
    unread: false,
    flagged: false,
    preview: "Noon works for me.",
    inSentOrDrafts: true,
  },
];

const draftRows: EmailRow[] = [
  {
    id: 41,
    subject: "Holiday schedule",
    from: [pilot],
    to: [{ name: null, email: "team@example.test" }],
    receivedAt: now - 3 * HOUR,
    unread: false,
    flagged: false,
    preview: "Draft of the holiday rota.",
    inSentOrDrafts: true,
    draft: true,
  },
];

/** The rows of a stub folder. */
/** Snoozed rows (card ux-56); the Snoozed folder (id 7) appears with the first. */
const snoozedRows: EmailRow[] = [];

function folderRows(mailboxId: unknown): EmailRow[] {
  const rows = mailboxId === 1 ? inbox : mailboxId === 2 ? draftRows : mailboxId === 3 ? sent : mailboxId === 7 ? snoozedRows : [];
  // Pinned rows first, as the stores list them (card ux-56); the sort is stable.
  return [...rows].sort((a, b) => Number(b.pinned === true) - Number(a.pinned === true));
}

/**
 * Rows in the order of a list sort (card ux-19), pinned first, as the stores
 * order them; the stub keeps no sizes, so Size keeps the date order. The
 * default order (newest first) leaves the rows as they are.
 */
function sortedRows(rows: EmailRow[], sort: unknown): EmailRow[] {
  const s = sort as { key?: string; descending?: boolean } | null | undefined;
  if (!s || (s.key === "date" && s.descending !== false)) return rows;
  const text = (r: EmailRow) => {
    if (s.key === "from") return (r.from[0]?.name || r.from[0]?.email || "").toLowerCase();
    if (s.key === "subject") return (r.subject ?? "").replace(/^((re|fwd?):\s*)+/i, "").toLowerCase();
    return "";
  };
  const order = (a: EmailRow, b: EmailRow) => {
    const key = s.key === "flagged" ? Number(a.flagged) - Number(b.flagged) : text(a) < text(b) ? -1 : text(a) > text(b) ? 1 : 0;
    const by = key !== 0 ? key : (a.receivedAt ?? 0) - (b.receivedAt ?? 0) || a.id - b.id;
    return s.descending ? -by : by;
  };
  return [...rows].sort((a, b) => Number(b.pinned === true) - Number(a.pinned === true) || order(a, b));
}

function snoozeRow(emailId: unknown, until: unknown) {
  const at = inbox.findIndex((r) => r.id === emailId);
  const row = at >= 0 ? inbox.splice(at, 1)[0] : snoozedRows.find((r) => r.id === emailId);
  if (!row) return;
  row.snoozedUntil = until as number;
  if (!snoozedRows.includes(row)) snoozedRows.push(row);
  if (!mailboxes.some((m) => m.id === 7)) {
    mailboxes.push({ id: 7, name: "Snoozed", role: "snoozed", parentId: null, total: 0, unread: 0, listComplete: true });
  }
}

const PIXEL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/**
 * A copy of the core's frame styles and document (`FRAME_STYLE`,
 * `QUOTE_FRAME_STYLE` and `html_document` in crates/core/src/message.rs), so the reading pane and the
 * quote look here as they do in the app. Keep the two in step.
 */
const frameStyle = (margin: string) =>
  `:where(body){margin:${margin};` +
  'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;' +
  "font-size:14px;line-height:1.55;color:#13201e;overflow-wrap:break-word}" +
  ":where(pre,blockquote){max-width:100%;box-sizing:border-box}" +
  ':where(img:not([height],[style*="height" i],td *,th *)){max-width:100%;height:auto}' +
  "pre{white-space:pre-wrap!important}" +
  "pre{overflow-wrap:anywhere!important}" +
  "pre,code,kbd,samp,tt{text-wrap-mode:wrap!important}" +
  "code,kbd,samp,tt{overflow-wrap:break-word!important}" +
  ":is(code,kbd,samp,tt):not(:is(td,th):not(:only-child) *){overflow-wrap:anywhere!important}" +
  ':is([style*="white-space:pre;" i],[style$="white-space:pre" i]):not(:is(td,th):not(:only-child),:is(td,th):not(:only-child) *){white-space:pre-wrap!important;overflow-wrap:anywhere!important}' +
  ':is(div,p,blockquote,li,dd,dt,center,section,article,header,footer,h1,h2,h3,h4,h5,h6):not(td *,th *)[style*="white-space:nowrap" i]{white-space:normal!important}';
const FRAME_STYLE = frameStyle("24px 28px");
/** `QUOTE_FRAME_STYLE`, used by `quote_document`. */
const QUOTE_FRAME_STYLE = frameStyle("12px 16px");
/** The core's `quote_document`: the frame of a complex original in the composer (card ux-91). */
export function quoteDocument(body: string): string {
  return htmlDocument(body, QUOTE_FRAME_STYLE);
}
function htmlDocument(body: string, style = FRAME_STYLE): string {
  return (
    `<!doctype html><html><head><meta charset="utf-8">` +
    `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; form-action 'none'">` +
    `<style>${style}</style></head><body>${body}</body></html>`
  );
}

const CONVERSATION_FIRST = 9001;

function conversationRows(): EmailRow[] {
  const c = typeof window !== "undefined" ? window.__nomailerStubConversation : undefined;
  if (!c) return [];
  const names = ["Avery Example", "Blake Example", "Casey Sample"];
  return Array.from({ length: c.size }, (_, i) => ({
    id: CONVERSATION_FIRST + i,
    subject: "Re: Warehouse move timeline",
    from: [{ name: names[i % 3] ?? null, email: `sender${i % 3}@example.test` }],
    receivedAt: now - (c.size - i) * HOUR,
    unread: c.unread?.includes(i) ?? false,
    flagged: false,
    preview: `Message ${i + 1} about the warehouse move.`,
  }));
}

function conversationMessage(id: number): Message | null {
  const row = conversationRows().find((r) => r.id === id);
  if (!row) return null;
  const i = id - CONVERSATION_FIRST;
  // Lengths differ, so each frame has a height of its own.
  const paragraphs = "<p>A paragraph of the reply, long enough to wrap across the width of the reading pane.</p>".repeat(1 + (i % 4) * 4);
  return {
    subject: row.subject,
    from: row.from,
    to: [{ name: "Pilot", email: "pilot@example.test" }],
    cc: [],
    date: row.receivedAt,
    text: row.preview,
    html: htmlDocument(`<p class="marker">Message ${i + 1}.</p>${paragraphs}`),
    blockedRemote: 0,
    remotePolicy: "ask",
    attachments: (window.__nomailerStubConversation?.attachments?.[i] ?? []).map((name, index) => ({
      index,
      name,
      contentType: "text/plain",
      size: 40,
      inline: false,
      shownInBody: false,
    })),
  };
}

function message(id: number): Message {
  const synthetic = conversationMessage(id);
  if (synthetic) return synthetic;
  const row = [...inbox, ...sent, ...draftRows].find((r) => r.id === id) ?? inbox[0]!;
  const body = typeof window !== "undefined" ? window.__nomailerStubBody : undefined;
  return {
    subject: row.subject,
    from: row.from,
    to: row.to ?? [pilot],
    cc: [],
    date: row.receivedAt,
    text: row.preview,
    html: htmlDocument(
      body ??
      `<p>${row.preview ?? ""}</p>` +
        `<p><a href="https://example.test/agenda">Agenda</a></p>` +
        `<p><img alt="chart" src="${PIXEL}" width="40" height="40"></p>` +
        `<div style="height:2000px">Long body</div>`,
    ),
    blockedRemote: 0,
    remotePolicy: "ask",
    attachments: [],
    importance: row.importance,
    sensitivity: typeof window !== "undefined" ? window.__nomailerStubSensitivity : undefined,
  };
}

const identities: Identity[] = [
  { id: 1, name: "Pilot", email: "pilot@example.test", htmlSignature: "", replySignature: null },
];

let nextDraft = 100;
const drafts = new Map<number, Draft>();
function newDraft(fields: Partial<Draft> = {}): Draft {
  const draft: Draft = {
    id: nextDraft++,
    accountId: 1,
    identityId: 1,
    to: "",
    cc: "",
    bcc: "",
    subject: "",
    bodyHtml: "",
    quote: null,
    sending: false,
    ...fields,
  };
  drafts.set(draft.id, draft);
  return draft;
}

const calendars: CalendarInfo[] = [
  {
    id: 1,
    name: "Calendar",
    isDefault: true,
    isVisible: true,
    mayWrite: true,
    mayDelete: true,
    color: null,
    colorPending: false,
    canSchedule: true,
  },
];

const occurrences: Occurrence[] = [
  {
    eventId: 21,
    recurrenceId: null,
    // Occurrence times are milliseconds, unlike the mail rows' seconds.
    start: (today + 10 * HOUR) * 1000,
    end: (today + 11 * HOUR) * 1000,
    allDay: false,
    title: "Team meeting",
    location: "Room 1",
    calendarIds: [1],
    recurring: false,
    myStatus: null,
    status: null,
    pending: false,
  },
];

const addressBooks: AddressBook[] = [
  {
    id: 1,
    name: "Contacts",
    isDefault: true,
    mayWrite: true,
    contacts: 4,
    groups: [{ id: 40, name: "Project team", members: 2 }],
  },
];

function contact(id: number, given: string, surname: string, title: string, organization: string, email: string, phone: string): Contact {
  return {
    id,
    accountId: 1,
    isGroup: false,
    displayName: `${given} ${surname}`.trim(),
    given,
    surname,
    title,
    organization,
    emails: email ? [{ key: `e${id}`, label: "work", value: email }] : [],
    phones: phone ? [{ key: `p${id}`, label: "mobile", value: phone }] : [],
    addresses: [],
    birthday: null,
    notes: "",
    members: [],
    bookIds: [1],
    mayWrite: true,
    pending: false,
  };
}

const contactCards: Contact[] = [
  contact(31, "Avery", "Example", "Planning lead", "Example Works", "avery@example.test", "+1 555 0100"),
  contact(32, "Blake", "Example", "", "", "blake@example.test", ""),
  contact(33, "Casey", "Sample", "Engineer", "Sample Labs", "casey@example.test", "+1 555 0102"),
  contact(34, "Dana", "Test", "", "Test Co", "", "+1 555 0103"),
];

function contactRow(c: Contact): ContactRow {
  const role = [c.title, c.organization].filter((x) => x !== "").join(" · ");
  return { id: c.id, name: c.displayName, given: c.given, surname: c.surname, subtitle: role || (c.emails[0]?.value ?? "") };
}

const groupCard: Contact = {
  ...contact(40, "", "", "", "", "", ""),
  isGroup: true,
  displayName: "Project team",
  members: [contactRow(contactCards[0]!), contactRow(contactCards[2]!)],
};

/** The master list of categories (card p4-23); kept for the page's life. */
let categoryList: CategoryDef[] = [
  { name: "Project X", colour: 2 },
  { name: "Customers", colour: 4 },
];

/** The due date a quick follow-up choice sets, as the core computes it (`followup.rs`). */
function stubDue(target: FollowUpTarget, today: string): string | null {
  const d = new Date(`${today}T12:00:00`);
  const fromMonday = (d.getDay() + 6) % 7;
  const add = (n: number) => {
    const x = new Date(d);
    x.setDate(x.getDate() + n);
    return `${x.getFullYear()}-${String(x.getMonth() + 1).padStart(2, "0")}-${String(x.getDate()).padStart(2, "0")}`;
  };
  switch (target.kind) {
    case "today":
      return add(0);
    case "tomorrow":
      return add(1);
    case "thisWeek":
      return add(Math.max(0, 4 - fromMonday));
    case "nextWeek":
      return add(7 - fromMonday);
    case "custom":
      return target.due;
    default:
      return null;
  }
}

/** Answers of the mail bridge; anything not listed falls back to {@link fallback}. */
/** The stored settings of account 1: IMAP and SMTP (card ux-41). */
const accountForm: AccountSettingsForm = {
  settings: {
    kind: "imap",
    server: "",
    username: "pilot@example.test",
    email: "pilot@example.test",
    incoming: { host: "imap.example.test", port: 993, security: "tls" },
    outgoing: { host: "smtp.example.test", port: 465, security: "tls" },
    leaveOnServer: false,
    leaveDays: 0,
  },
  kinds: ["jmap", "imap"],
};

/** A passed test of `settings`: every server signed in, the same mailbox. */
function passedTest(settings: ConnectionSettings): SettingsTestReport {
  const signedIn = { signedIn: true, kind: null, message: null };
  const servers: ServerCheck[] =
    settings.kind === "jmap"
      ? [{ role: "server", protocol: "JMAP", host: new URL(settings.server).hostname, port: 443, security: "https", ...signedIn }]
      : [
          { role: "incoming", protocol: settings.kind === "pop3" ? "POP3" : "IMAP", ...settings.incoming!, ...signedIn },
          { role: "outgoing", protocol: "SMTP", ...settings.outgoing!, ...signedIn },
        ];
  return { servers, verdict: "same", movedBecause: null, gained: [], lost: [], passed: true };
}

/**
 * A test of account 1 against another server type (card ux-41, slices 3
 * to 5): every server signed in, a moved mailbox with pending changes of
 * each group.
 */
export function movedTest(settings: ConnectionSettings): SettingsTestReport {
  return {
    ...passedTest(settings),
    verdict: "moved",
    movedBecause: "protocol",
    gained: ["Calendars", "Contacts"],
    pending: {
      kept: ["Send 'Quarterly plan'", "Rules"],
      held: ["Flag 'Invoice 1182'"],
      notMade: ["Move 'Invoice 1182' to Vendors"],
      heldSends: 0,
      unconfirmedSends: 0,
    },
    localMail: null,
    storedBytes: 52_428_800,
    restartDownloads: false,
  };
}

/** Repair of account 1 against a domain that publishes other servers (card ux-41, slice 2). */
const repairReport: RepairReport = {
  address: "pilot@example.test",
  servers: [
    { role: "incoming", protocol: "IMAP", host: "imap.example.test", port: 993, security: "tls", signedIn: true, kind: null, message: null },
    { role: "outgoing", protocol: "SMTP", host: "smtp.example.test", port: 465, security: "tls", signedIn: true, kind: null, message: null },
  ],
  signedIn: true,
  found: {
    settings: {
      ...accountForm.settings,
      incoming: { host: "mail.example.test", port: 993, security: "tls" },
      outgoing: { host: "smtp.example.test", port: 587, security: "starttls" },
    },
    via: "the autoconfig file of example.test",
  },
  canUse: true,
  tried: [],
  outcome: "differs",
  rows: [
    { key: "kind", current: "IMAP", found: "IMAP", differs: false },
    { key: "server", current: "imap.example.test", found: "mail.example.test", differs: true },
    { key: "security", current: "993 \u00b7 tls", found: "993 \u00b7 tls", differs: false },
    { key: "outgoing", current: "smtp.example.test", found: "smtp.example.test", differs: false },
    { key: "outgoingSecurity", current: "465 \u00b7 tls", found: "587 \u00b7 starttls", differs: true },
  ],
};

const answers: Record<string, Answer> = {
  coreVersion: "0.0.0-e2e",
  accountSettings: accountForm,
  repairAccount: repairReport,
  testAccountSettings: (_id: unknown, settings: unknown) => passedTest(settings as ConnectionSettings),
  changeAccountSettings: (_id: unknown, settings: unknown) => ({ saved: true, report: passedTest(settings as ConnectionSettings) }),
  localMailStatus: { count: 0, bytes: 0, duplicates: 0, heldWaiting: 0, heldDropped: 0, uploadPending: false },
  dismissDroppedChanges: undefined,
  uploadLocalFolder: 7,
  uploadLocalEmails: 8,
  copyFolderToAccount: 9,
  removeLocalDuplicates: 0,
  listAccounts: accounts,
  listMailboxes: mailboxes,
  listEmails: (mailboxId: unknown, offset: unknown) => (offset === 0 ? folderRows(mailboxId) : []),
  snoozeEmail: (emailId: unknown, _mailboxId: unknown, until: unknown) => snoozeRow(emailId, until),
  unsnoozeEmail: (emailId: unknown) => {
    const at = snoozedRows.findIndex((r) => r.id === emailId);
    if (at < 0) return;
    const [row] = snoozedRows.splice(at, 1);
    if (row) {
      row.snoozedUntil = null;
      inbox.push(row);
    }
  },
  wakeSnoozed: 0,
  pinEmail: (emailId: unknown, _mailboxId: unknown, pinned: unknown) => {
    const row = [...inbox, ...sent, ...snoozedRows].find((r) => r.id === emailId);
    if (row) row.pinned = pinned as boolean;
  },
  listConversations: (mailboxId: unknown, offset: unknown, _limit: unknown, _read: unknown, sort: unknown) => {
    if (offset !== 0) return [];
    const rows = folderRows(mailboxId).map((r) => ({ ...r, count: 1, unreadCount: r.unread ? 1 : 0 }));
    if (mailboxId !== 1) return sortedRows(rows, sort);
    const convo = conversationRows();
    const newest = convo[convo.length - 1];
    return sortedRows(newest ? [{ ...newest, count: convo.length, unreadCount: convo.filter((r) => r.unread).length }, ...rows] : rows, sort);
  },
  listConversation: (emailId: unknown) => {
    const convo = conversationRows();
    return convo.some((r) => r.id === emailId) ? convo : inbox.filter((r) => r.id === emailId);
  },
  syncAccount: { full: false, stored: 0, removed: 0 },
  // An account opened is current unless a test says otherwise (card p2-34).
  syncDue: false,
  previewSubscription: { name: "Team Holidays", colour: "#40e0d0", events: 12, refreshMinutes: 240, host: "cal.example.test" },
  changeSubscriptionAddress: { name: "Team Holidays", colour: null, events: 3, refreshMinutes: 60, host: "cal.example.test" },
  addSubscription: (_address: unknown, name: unknown, colour: unknown) => ({
    id: 50,
    name: String(name) || "Team Holidays",
    username: "",
    isDefault: false,
    calendar: true,
    contacts: false,
    mail: false,
    host: "cal.example.test",
    colour: typeof colour === "number" ? colour : 2,
  }),
  refreshSubscription: { full: true, stored: 12, removed: 0 },
  davSyncStates: [],
  syncPimOnOpen: [],
  discoverDav: (address: unknown, url: unknown) => ({
    status: "found",
    domain: url ? "dav.example.test" : String(address).split("@")[1] ?? "example.test",
    calHost: "dav.example.test",
    cardHost: "dav.example.test",
    via: url ? "manual" : "srv",
    mailHost: null,
    looked: [{ dns: "example.test", url: null }, { dns: null, url: "https://example.test/.well-known/caldav" }],
  }),
  setDavSamePassword: undefined,
  setDavPairing: undefined,
  changeDavServers: (_id: unknown, calendars: unknown, contacts: unknown) => ({ calendars, contacts, changed: true }),
  repairDav: { calendars: "https://dav.example.test/dav/cal/user/", contacts: "https://dav.example.test/dav/card/user/", changed: false },
  addDavAccount: (request: unknown) => ({
    id: 51,
    name: "Calendars and contacts",
    username: (request as { address?: string })?.address ?? "",
    isDefault: false,
    calendar: true,
    contacts: true,
    mail: false,
    host: "dav.example.test",
    colour: 3,
    dav: {
      calendars: "https://dav.example.test/dav/cal/user/",
      contacts: "https://dav.example.test/dav/card/user/",
      address: (request as { address?: string })?.address ?? "",
      via: "srv",
    },
  }),
  loadMessage: (emailId: unknown) => message(Number(emailId)),
  listIdentities: identities,
  createDraft: () => newDraft(),
  // Only the recipient and a plain body: the core's reading is tested there.
  createAddressDraft: (address: unknown) => {
    const url = new URL(String(address));
    const body = url.searchParams.get("body") ?? "";
    return newDraft({
      to: decodeURIComponent(url.pathname),
      subject: url.searchParams.get("subject") ?? "",
      bodyHtml: body === "" ? "" : `<p>${body.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</p>`,
    });
  },
  createReply: (emailId: unknown, mode: unknown) => {
    const row = inbox.find((r) => r.id === emailId);
    const sender = row?.from[0];
    const who = sender?.name ? `${sender.name} <${sender.email}>` : (sender?.email ?? "");
    const esc = (t: string) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const forward = mode === "forward";
    // Shaped like the core's body of a reply or forward (`compose.rs`, card
    // ux-91): the rule, the header block, then the original, all editable.
    const bodyHtml =
      `<hr><p><strong>From:</strong> ${esc(who)}<br><strong>Sent:</strong> Friday, 20 November 2026 09:00<br>` +
      `<strong>To:</strong> Pilot &lt;pilot@example.test&gt;<br><strong>Subject:</strong> ${esc(row?.subject ?? "")}</p>` +
      `<p>${esc(row?.preview ?? "")}</p>`;
    return newDraft({
      to: forward ? "" : (sender?.email ?? ""),
      subject: `${forward ? "Fwd" : "Re"}: ${row?.subject ?? ""}`,
      bodyHtml,
      isReply: true,
      // As the core does (card ux-97, D96): the original's level.
      sensitivity: (typeof window !== "undefined" ? window.__nomailerStubSensitivity : undefined) ?? "normal",
    });
  },
  loadDraft: (draftId: unknown) => drafts.get(Number(draftId)) ?? newDraft(),
  // As the core does: a new draft on the other account replaces the old one.
  moveDraft: (draftId: unknown, accountId: unknown, fields: unknown) => {
    const old = drafts.get(Number(draftId));
    drafts.delete(Number(draftId));
    const { id: _old, ...kept } = old ?? newDraft();
    return newDraft({ ...kept, ...(fields as Partial<Draft>), accountId: Number(accountId) });
  },
  draftForEmail: null,
  receiptState: { state: "none", to: [], elsewhere: false },
  reportSummary: null,
  deliveryReceipts: true,
  getCategoryList: () => categoryList,
  setCategoryList: (_account: unknown, list: unknown) => {
    categoryList = structuredClone(list) as CategoryDef[];
    return undefined;
  },
  // Kept on the row, as the store keeps the keyword, so the list shows it after the refresh.
  setCategory: (emailId: unknown, name: unknown, on: unknown) => {
    const row = inbox.find((r) => r.id === emailId);
    if (!row) return undefined;
    const key = String(name).trim().toLowerCase();
    const rest = (row.categories ?? []).filter((c) => c !== key);
    row.categories = on ? [...rest, key].sort() : rest;
    return undefined;
  },
  setFollowUp: (emailId: unknown, target: unknown, context: unknown) => {
    const row = inbox.find((r) => r.id === emailId);
    if (!row) return undefined;
    const t = target as FollowUpTarget;
    row.flagged = t.kind !== "clear" && t.kind !== "complete";
    row.complete = t.kind === "complete";
    row.due = row.flagged ? stubDue(t, (context as DateContext).today) : null;
    return undefined;
  },
  getNotifications: false,
  getPrivacy: { remoteImages: "ask", allowedSenders: [], allowedDomains: [] },
  getNotifySettings: { dockBadge: false, accounts: [] },
  getTraySettings: { shown: true, details: true, place: "menuBar" },
  previewProblemReport: "Synthetic report",
  supportContact: "support@example.test",
  sendProblemReport: 501,
  getAutoReplies: {
    supported: true,
    hasHtml: false,
    pending: false,
    error: null,
    enabled: false,
    from: null,
    until: null,
    subject: "",
    message: "",
  },
  getSignatureState: { pending: [], error: null },
  // Kept, so a composer opened later in the same page gets the saved signature.
  setSignature: (_account: unknown, identityId: unknown, html: unknown, reply: unknown) => {
    const identity = identities.find((i) => i.id === identityId);
    if (!identity) return undefined;
    identity.htmlSignature = String(html);
    if (reply) identity.replySignature = structuredClone(reply) as Identity["replySignature"];
    return undefined;
  },
  // Templates and quick text (card ux-57): kept in the page, so a composer
  // opened later sees what Settings saved. Tests override any of these.
  getTemplates: () => ({ templates: structuredClone(templates), pending: [], error: null }),
  saveTemplate: (accountId: unknown, templateId: unknown, input: unknown) => {
    const fields = input as TemplateInput;
    const existing = templates.find((t) => t.id === templateId);
    if (existing) {
      Object.assign(existing, fields, { updated: Date.now() });
      return existing.id;
    }
    const id = Math.max(0, ...templates.map((t) => t.id)) + 1;
    templates.push({ id, accountId: Number(accountId), ...fields, updated: Date.now() });
    return id;
  },
  deleteTemplate: (templateId: unknown) => {
    const at = templates.findIndex((t) => t.id === templateId);
    if (at >= 0) templates.splice(at, 1);
    return undefined;
  },
  exportTemplate: "Template.eml",
  importTemplates: { imported: 1, skipped: 0 },
  getRules: {
    supported: true,
    script: null,
    base: "",
    expected: null,
    rows: [],
    folders: [],
    blocked: [],
    reserved: null,
    unreadable: null,
    pending: false,
    error: null,
    conflict: null,
    local: false,
    webmailFilters: [],
  },
  setRules: { conflict: null },
  runLocalRules: { total: 0, matched: 0, changed: 0, failed: 0 },
  deleteKeptRules: undefined,
  folderDeletion: "deletedItems",
  deleteMailbox: "deletedItems",
  loadOlder: { stored: 0, complete: true },
  getUpdateState: { version: "0.0.0", channel: "stable", channels: ["stable"], configured: false },
  checkForUpdate: null,
  findContact: null,
  listAddressBooks: addressBooks,
  folderShares: [],
  collectionShares: [],
  shareFolder: undefined,
  shareCollection: undefined,
  searchPrincipals: (_account: unknown, text: unknown) =>
    [
      { id: "p2", name: "Robin Example", email: "robin@example.test", kind: "individual" },
      { id: "p3", name: "Sam Example", email: "sam@example.test", kind: "individual" },
    ].filter((p) => `${p.name} ${p.email}`.toLowerCase().includes(String(text).toLowerCase())),
  sharedWithMe: [],
  // The organization's directory (card p4-21): not read yet unless a test says otherwise.
  directoryList: { state: "unknown", refreshedAt: null, entries: [] },
  refreshDirectory: { state: "unknown", refreshedAt: null, entries: [] },
  listContacts: (_account: unknown, _book: unknown, query: unknown) => {
    const words = String(query ?? "").toLowerCase().split(/\s+/).filter(Boolean);
    return contactCards
      .filter((c) => words.every((w) => `${c.displayName} ${c.emails.map((e) => e.value).join(" ")}`.toLowerCase().includes(w)))
      .map(contactRow);
  },
  getContact: (id: unknown) => (Number(id) === groupCard.id ? groupCard : contactCards.find((c) => c.id === Number(id)) ?? contactCards[0]),
  contactRecentMail: (id: unknown) => {
    const card = contactCards.find((c) => c.id === Number(id));
    const mine = new Set((card?.emails ?? []).map((e) => e.value.toLowerCase()));
    return inbox.filter((r) => r.from.some((a) => mine.has(a.email.toLowerCase())));
  },
  contactUpcomingEvents: (id: unknown) =>
    Number(id) === 31
      ? [
          {
            eventId: 501,
            recurrenceId: null,
            start: (now + 26 * HOUR) * 1000,
            end: (now + 27 * HOUR) * 1000,
            allDay: false,
            title: "Planning review",
            location: "Room A",
            calendarIds: [1],
            outsideWindow: false,
          },
        ]
      : [],
  searchPim: { events: [], eventTotal: 0, contacts: [], contactTotal: 0 },
  attachImage: [],
  attachFiles: [],
  attachFileData: [],
  // Card ux-94: no system emoji picker in the browser; the composer names the key.
  showCharacterPalette: false,
  // Card p4-22: no contact photos unless a test says otherwise; attachment
  // bytes are a short text file.
  contactPhotos: {},
  attachmentData: () => new TextEncoder().encode("Synthetic attachment text.\nSecond line."),
  saveAllAttachments: (_id: unknown, indexes: unknown) => ({
    folder: "Reports",
    saved: Array.isArray(indexes) ? indexes.length : 0,
    failed: [],
  }),
  eventAttachmentData: () => new TextEncoder().encode("Synthetic event attachment."),
  draftAttachmentData: () => new TextEncoder().encode("Synthetic draft attachment text."),
  saveEventAttachment: (_e: unknown, _k: unknown, name: unknown) => String(name),
  removeAttachment: [],
  "calendar.listCalendars": calendars,
  "calendar.listOccurrences": occurrences,
  "calendar.loadInvitation": null,
};

/**
 * Values that are properties, not methods, by their path. The desktop's
 * answers are the defaults; a test that wants the web client's sets
 * `window.__nomailerStubProps` before the page loads (`hasComposerWindow`
 * false, `calendar.reminders.inPage` true, and so on).
 */
const properties: Record<string, unknown> = {
  offersImap: true,
  offersSubscriptions: true,
  offersDav: true,
  // Files in and out (card p4-20): a message window, no native drag.
  hasMessageWindow: true,
  // The platform's own value, so that the checks see the app's sandbox (D119).
  framesOpenMailAddresses: typeof navigator !== "undefined" && /Mac/i.test(navigator.platform),
  showsOfficeFiles: true,
  canDragOut: false,
  backfillOnScroll: false,
  unifiedViews: true,
  copyFolders: true,
  oauth: null,
  "calendar.scheduling": true,
  "calendar.reminders.inPage": false,
  "settings.window": true,
  "settings.hiddenPages": [],
  "settings.hidden": [],
  "settings.passwordsKept": "keychain",
};

const listeners = new Map<string, Set<(payload: unknown) => void>>();

/** The synthetic templates and quick text of the stub account. */
const templates: Template[] = [
  {
    id: 1,
    accountId: 1,
    kind: "template",
    name: "Weekly status",
    subject: "Status for the week",
    html: "<p>Hello team,</p><p>Here is the status for this week.</p>",
    to: "team@example.test",
    cc: "",
    bcc: "",
    trigger: null,
    updated: 1_700_000_000_000,
  },
  {
    id: 2,
    accountId: 1,
    kind: "quick-text",
    name: "Thanks",
    subject: "",
    html: "<p>Thank you for your message. I will reply shortly.</p>",
    to: "",
    cc: "",
    bcc: "",
    trigger: ";ty",
    updated: 1_700_000_000_000,
  },
];

const state: StubState = {
  calls: [],
  emit(method, payload) {
    for (const handler of listeners.get(method) ?? []) handler(payload);
  },
  listenerCount() {
    let n = 0;
    for (const set of listeners.values()) n += set.size;
    return n;
  },
};
if (typeof window !== "undefined") window.__nomailerStub = state;

/** The answer of a method nobody listed: lists are empty, writes succeed. */
function fallback(name: string): Answer {
  return /^(list|search|import(Jobs)?$|suggest)/.test(name) ? [] : undefined;
}

function answer(method: string, args: unknown[]): Promise<unknown> {
  state.calls.push({ method, args });
  const overrides = typeof window !== "undefined" ? (window.__nomailerStubOverrides ?? {}) : {};
  const name = method.slice(method.lastIndexOf(".") + 1);
  if (/^on[A-Z]/.test(name) && typeof args[0] === "function") {
    const handler = args[0] as (payload: unknown) => void;
    const set = listeners.get(method) ?? new Set();
    set.add(handler);
    listeners.set(method, set);
    return Promise.resolve(() => set.delete(handler));
  }
  const given = method in overrides ? overrides[method] : method in answers ? answers[method] : fallback(name);
  try {
    const value = typeof given === "function" ? (given as (...a: unknown[]) => unknown)(...args) : given;
    // A fresh copy, so the UI cannot change the stub's data. An override may
    // answer with a promise, to hold an answer back (loading states).
    return Promise.resolve(value).then(
      (v) => (v === undefined ? undefined : structuredClone(v)),
      (e: unknown) => Promise.reject(toBridgeError(e)),
    );
  } catch (error) {
    // An override throws `{kind, message}` for an error with a kind.
    return Promise.reject(toBridgeError(error));
  }
}

/**
 * A member at `path`: callable (a method, answered by {@link answer}) and
 * with members of its own (`calendar.reminders.onOpenItem`). Its target is a
 * function, so Svelte's `$state` does not wrap it in a proxy of its own.
 */
function member(path: string): unknown {
  return new Proxy(() => undefined, {
    get(_, key) {
      // Not a thenable: the bridge is resolved through a promise.
      if (typeof key !== "string" || key === "then") return undefined;
      const full = path === "" ? key : `${path}.${key}`;
      const given = typeof window !== "undefined" ? (window.__nomailerStubProps ?? {}) : {};
      if (full in given) return given[full];
      if (full in properties) return properties[full];
      return member(full);
    },
    apply(_, __, args: unknown[]) {
      return answer(path, args);
    },
  });
}

/** The bridge the e2e build uses in place of the desktop or web one. */
export const bridge = member("") as CoreBridge;
