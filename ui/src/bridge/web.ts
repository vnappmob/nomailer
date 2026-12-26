import { isHttps } from "../lib/signInProfile";
import init, * as core from "nomailer-wasm";
import * as oauth from "../oauth/session";
import type {
  Account,
  CoreBridge,
  DraftAttachment,
  EmailRow,
  EmlFile,
  ExportProgress,
  FileDropEvent,
  ImportedTemplates,
  Message,
} from "./types";
import { toBridgeError } from "./errors";
import { categoryStorage } from "../lib/categories";
import { warningId } from "../lib/mailLinks";
import { textLinksOn } from "../lib/prefs";
import { isSupportAddress, readSupportContact, SUPPORT_ADDRESS_HINT, writeSupportContact } from "../lib/reportProblem";
import { followVisibility, parseSyncError } from "./webPush";

/**
 * Bridge for the web shell: the core compiled to WebAssembly, running in the
 * page with an in-memory store (architecture document, "P4: web shell
 * foundation"). Settings show in a dialog of the page; the pages the web
 * client cannot back are listed in `settings` ("P4: web parity: Settings,
 * automatic replies, rules and the problem report").
 */

const ready = init();

/** Accounts added by the browser sign-in; a sign-out removes these. */
const oauthAccounts = new Set<number>();

// The page owns the OAuth tokens; the core asks for one whenever it connects,
// and names the token the server has just refused so that it is renewed.
void ready.then(() => core.setTokenProvider((rejected) => oauth.accessToken(rejected ?? undefined)));

// Push syncs less often while the tab is hidden ("P4: push in the web client").
void ready.then(() => followVisibility(document, (visible) => core.setPageVisible(visible)));

/** Calls an exported function and parses its JSON answer. A rejection is the
 * core's user-facing text, or `{kind, message}` for an error with a kind; it
 * becomes an Error (a `BridgeError` with the kind), as the UI expects. */
async function call<T>(f: () => string | Promise<string>): Promise<T> {
  await ready;
  let text: string;
  try {
    text = await f();
  } catch (e) {
    throw toBridgeError(e);
  }
  return JSON.parse(text) as T;
}

/** Windows of the page asking about a suspicious link (one: the page itself). */
const mailLinkHandlers = new Set<(id: string) => void>();
const mailAddressHandlers = new Set<(address: string) => void>();

const notYet = (what: string) => () =>
  Promise.reject(new Error(`${what} is not available in the web client yet.`));

/** Lets the user pick files and returns their names and contents. Called
 * from a click handler: the picker opens only inside a user gesture, so
 * nothing is awaited before it. Resolves with no files when the user cancels. */
function pickFiles(): Promise<{ name: string; data: Uint8Array }[]> {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.addEventListener("change", async () => {
      try {
        const files = Array.from(input.files ?? []);
        resolve(
          await Promise.all(
            files.map(async (f) => ({ name: f.name, data: new Uint8Array(await f.arrayBuffer()) })),
          ),
        );
      } catch (e) {
        reject(e);
      }
    });
    input.addEventListener("cancel", () => resolve([]));
    input.click();
  });
}

/** The viewer's IANA time zone, for events without one of their own. */
const browserZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

type Handlers<A extends unknown[] = []> = Set<(...args: A) => void>;
const reminderChanged: Handlers = new Set();
const reminderShow: Handlers = new Set();
const reminderOpen: Handlers<[number, string | null, number | undefined]> = new Set();

const webCategories = categoryStorage(() => localStorage);

function fire(set: Handlers): void {
  for (const h of set) h();
}

function subscribe<A extends unknown[]>(set: Handlers<A>, h: (...args: A) => void): Promise<() => void> {
  set.add(h);
  return Promise.resolve(() => void set.delete(h));
}

/**
 * Hands bytes to the browser as a download. The file is never opened by the
 * page: an `<a download>` on a blob address saves it, whatever its type, so
 * an HTML attachment cannot run in the page's origin. The name has no
 * directory part (the core strips it).
 */
function download(name: string, data: Uint8Array | string, type = "application/octet-stream"): string {
  const url = URL.createObjectURL(new Blob([data as BlobPart], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.rel = "noopener";
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
  return name;
}

// ---- files in and out (card p4-20) -----------------------------------------------

/** Message files open in the viewer, by token. The page keeps the bytes; nothing is stored. */
const emlFiles = new Map<string, { name: string; data: Uint8Array }>();
let emlCount = 0;

/** The largest message file opened, as on the desktop. */
const MAX_EML_BYTES = 50 * 1024 * 1024;

async function openEmlBytes(name: string, data: Uint8Array): Promise<EmlFile> {
  if (!/\.eml$/i.test(name)) throw new Error("NoMailer opens message files with the extension .eml.");
  if (data.length > MAX_EML_BYTES) {
    throw new Error("This file is larger than 50 MB, which is more than NoMailer opens as a message.");
  }
  const message = await call<Message>(() => core.renderRaw(data, false, textLinksOn()));
  // A file with no header block is not a message (the desktop checks the same).
  if (message.from.length === 0 && message.to.length === 0 && message.subject === null && message.date === null) {
    throw new Error("This file does not look like an email message.");
  }
  const token = `eml-${++emlCount}`;
  emlFiles.set(token, { name, data });
  return { token, name, size: data.length, message };
}

function openedEml(token: string): { name: string; data: Uint8Array } {
  const file = emlFiles.get(token);
  if (!file) throw new Error("This message file is no longer open. Open it again.");
  return file;
}

/** Lets the user pick one message file. Like `pickFiles`: nothing is awaited before the picker. */
function pickEml(): Promise<File | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = ".eml,message/rfc822";
    input.addEventListener("change", () => resolve(input.files?.[0] ?? null));
    input.addEventListener("cancel", () => resolve(null));
    input.click();
  });
}

const exportHandlers: Handlers<[ExportProgress]> = new Set();
let exportCancelled = false;
let exportRunning = false;

/** Whether a drag carries files (not text or a message row of the list). */
const carriesFiles = (e: DragEvent): boolean => Array.from(e.dataTransfer?.types ?? []).includes("Files");

/** The file name of a saved problem report, as on the desktop. */
export const REPORT_FILE = "nomailer-problem-report.txt";

export const bridge: CoreBridge = {
  coreVersion: async () => {
    await ready;
    return core.coreVersion();
  },
  listAccounts: () => call(() => core.listAccounts()),
  discoverServer: (email) => call(() => core.discoverServer(email)),
  addAccount: (server, username, password) =>
    call(() => core.addAccount(server, username, password)),
  offersImap: false,
  offersSubscriptions: false,
  previewSubscription: notYet("Calendar subscriptions"),
  addSubscription: notYet("Calendar subscriptions"),
  changeSubscriptionAddress: notYet("Calendar subscriptions"),
  refreshSubscription: notYet("Calendar subscriptions"),
  offersDav: false,
  discoverDav: notYet("CalDAV and CardDAV accounts"),
  addDavAccount: notYet("CalDAV and CardDAV accounts"),
  setDavSamePassword: notYet("CalDAV and CardDAV accounts"),
  setDavPairing: notYet("CalDAV and CardDAV accounts"),
  changeDavServers: notYet("CalDAV and CardDAV accounts"),
  repairDav: notYet("CalDAV and CardDAV accounts"),
  davSyncStates: () => Promise.resolve([]),
  createCollection: notYet("Creating calendars and address books"),
  listRefusedCreates: () => Promise.resolve([]),
  retryCreateCollection: notYet("Creating calendars and address books"),
  syncPimOnOpen: () => Promise.resolve([]),
  onDavSync: () => Promise.resolve(() => {}),
  addImapAccount: () =>
    Promise.reject(
      new Error(
        "IMAP accounts are not available in the web client: browsers cannot connect to IMAP servers.",
      ),
    ),
  addPop3Account: () =>
    Promise.reject(
      new Error(
        "POP3 accounts are not available in the web client: browsers cannot connect to POP3 servers.",
      ),
    ),
  removeAccount: (accountId) => call(() => core.removeAccount(accountId)),
  getNotifications: () => Promise.resolve(false),
  setNotifications: notYet("Notifications"),
  renameAccount: notYet("Renaming an account"),
  setAccountColour: (accountId, colour) => call(() => core.setAccountColour(accountId, colour ?? 0)),
  setAccountInPane: (accountId, inPane) => call(() => core.setAccountInPane(accountId, inPane)),
  setAccountOrder: (accountIds) => call(() => core.setAccountOrder(new Float64Array(accountIds))),
  updatePassword: (accountId, password) => call(() => core.updatePassword(accountId, password)),
  // Microsoft sign-in needs IMAP, which the web client cannot open (D84).
  startOAuthSignIn: () => Promise.reject(new Error("Add this account in the NoMailer desktop app.")),
  reopenOAuthSignIn: () => Promise.reject(new Error("Add this account in the NoMailer desktop app.")),
  cancelOAuthSignIn: () => Promise.resolve(),
  waitOAuthSignIn: () => Promise.reject(new Error("Add this account in the NoMailer desktop app.")),
  finishOAuthSignIn: () => Promise.reject(new Error("Add this account in the NoMailer desktop app.")),
  // Changing an account's settings is desktop only (D51); the page hides it.
  accountSettings: notYet("Changing account settings"),
  testAccountSettings: notYet("Changing account settings"),
  repairAccount: notYet("Repairing account settings"),
  changeAccountSettings: notYet("Changing account settings"),
  localMailStatus: () =>
    Promise.resolve({ count: 0, bytes: 0, duplicates: 0, heldWaiting: 0, heldDropped: 0, uploadPending: false }),
  dismissDroppedChanges: notYet("Changing account settings"),
  setDefaultAccount: notYet("The default account"),
  // The web client asks per message and keeps no trust list (D52).
  getPrivacy: () => Promise.resolve({ remoteImages: "ask", allowedSenders: [], allowedDomains: [] }),
  setRemoteImages: notYet("Remote-image settings"),
  allowImagesFrom: notYet("Remote-image settings"),
  removeAllowedSender: notYet("Remote-image settings"),
  allowImagesFromDomain: notYet("Remote-image settings"),
  removeAllowedDomain: notYet("Remote-image settings"),
  getNotifySettings: () => Promise.resolve({ dockBadge: false, accounts: [] }),
  setNotifyFolders: notYet("Notifications"),
  setDockBadge: notYet("Notifications"),
  // A browser has no tray (card ux-107).
  getTraySettings: () => Promise.resolve({ shown: false, details: true, place: "systemTray" }),
  setTraySettings: notYet("The tray icon"),
  previewProblemReport: () => call(() => core.previewProblemReport()),
  // The core redacts the text the user saw once more; the browser saves it
  // as a download, without asking where.
  saveProblemReport: async (text, about, description) => {
    const final = await call<string>(() =>
      core.finalProblemReport(text, about ? JSON.stringify(about) : undefined, description),
    );
    return download(REPORT_FILE, final, "text/plain;charset=utf-8");
  },
  // The browser keeps the support contact in the page's local storage (card ux-127).
  supportContact: () => Promise.resolve(readSupportContact()),
  setSupportContact: (address) => {
    const a = address.trim();
    if (a !== "" && !isSupportAddress(a)) return Promise.reject(new Error(SUPPORT_ADDRESS_HINT));
    writeSupportContact(a);
    return Promise.resolve();
  },
  sendProblemReport: (message) =>
    call<number>(() => core.sendProblemReport(JSON.stringify({ ...message, to: readSupportContact() }))),
  listMailboxes: (accountId) => call(() => core.listMailboxes(accountId)),
  listEmails: (mailboxId, offset, limit, sort) =>
    call(() => core.listEmails(mailboxId, offset, limit, sort ? JSON.stringify(sort) : undefined)),
  listConversations: (mailboxId, offset, limit, read, sort) =>
    call(() => core.listConversations(mailboxId, offset, limit, read, sort ? JSON.stringify(sort) : undefined)),
  // The web client stores only the open folder (D49), so it offers no unified views.
  unifiedViews: false,
  copyFolders: false,
  listViewEmails: () => Promise.reject(new Error("All Inboxes, Unread and Flagged are available in the desktop app.")),
  listViewConversations: () => Promise.reject(new Error("All Inboxes is available in the desktop app.")),
  listConversation: (emailId) => call(() => core.listConversation(emailId)),
  syncAccount: (accountId) => call(() => core.syncAccount(accountId)),
  loadMessage: (emailId, showImages) => call(() => core.loadMessage(emailId, showImages, textLinksOn())),
  listIdentities: (accountId) => call(() => core.listIdentities(accountId)),
  createDraft: (accountId) => call(() => core.createDraft(accountId)),
  createAddressDraft: (address, emailId, accountId) => call(() => core.createAddressDraft(address, emailId ?? undefined, accountId ?? undefined)),
  createReply: (emailId, mode) => call(() => core.createReply(emailId, mode)),
  loadDraft: (draftId) => call(() => core.loadDraft(draftId)),
  saveDraft: (draftId, fields) => call(() => core.saveDraft(draftId, JSON.stringify(fields))),
  sendDraft: (draftId, fields, sendAt) => call(() => core.sendDraft(draftId, JSON.stringify(fields), sendAt ?? undefined)),
  unscheduleDraft: (draftId) => call(() => core.unscheduleDraft(draftId)),
  delayedSendLimit: (accountId) => call(() => core.delayedSendLimit(accountId)),
  receiptState: (emailId, policy, outsideDomain) => call(() => core.receiptState(emailId, policy, outsideDomain)),
  answerReceipt: (emailId, send) => call(() => core.answerReceipt(emailId, send)),
  reportSummary: (emailId) => call(() => core.reportSummary(emailId)),
  deliveryReceipts: (accountId) => call(() => core.deliveryReceipts(accountId)),
  setCategory: (emailId, name, on) => call(() => core.setCategory(emailId, name, on)),
  setFollowUp: (emailId, target, context) =>
    call(() => core.setFollowUp(emailId, JSON.stringify(target), JSON.stringify(context))),
  // The master list is a preference of the device (D43): the browser keeps it.
  getCategoryList: (accountId) => Promise.resolve(webCategories.get(accountId)),
  setCategoryList: (accountId, list) => {
    try {
      webCategories.set(accountId, list);
      return Promise.resolve();
    } catch (e) {
      return Promise.reject(e instanceof Error ? e : new Error(String(e)));
    }
  },
  accountQuota: (accountId) => call(() => core.accountQuota(accountId)),
  moveDraft: (draftId, accountId, fields) => call(() => core.moveDraft(draftId, accountId, JSON.stringify(fields))),
  discardDraft: (draftId) => call(() => core.discardDraft(draftId)),
  reopenDraft: (draftId) => call(() => core.reopenDraft(draftId)),
  retryDraft: (draftId) => call(() => core.retryDraft(draftId)),
  draftForEmail: (emailId) => call(() => core.draftForEmail(emailId)),
  listOutbox: (accountId) => call(() => core.listOutbox(accountId)),
  setRead: (emailId, read) => call(() => core.setRead(emailId, read)),
  setFlagged: (emailId, flagged) => call(() => core.setFlagged(emailId, flagged)),
  moveEmail: (emailId, fromMailboxId, toMailboxId) =>
    call(() => core.moveEmail(emailId, fromMailboxId ?? undefined, toMailboxId)),
  deleteEmail: (emailId) => call(() => core.deleteEmail(emailId)),
  moveConversation: (emailId, fromMailboxId, toMailboxId) =>
    call(() => core.moveConversation(emailId, fromMailboxId, toMailboxId)),
  deleteConversation: (emailId, mailboxId) =>
    call(() => core.deleteConversation(emailId, mailboxId)),
  setConversationFlagged: (emailId, mailboxId, flagged) =>
    call(() => core.setConversationFlagged(emailId, mailboxId, flagged)),
  destroyEmail: (emailId) => call(() => core.destroyEmail(emailId)),
  listFailedChanges: (accountId) => call(() => core.listFailedChanges(accountId)),
  listRefusedPimChanges: (accountId) => call(() => core.listRefusedPimChanges(accountId)),
  dismissRefusedPimChange: (accountId, id) => call(() => core.dismissRefusedPimChange(accountId, id)),
  dismissChange: (accountId, operationId) =>
    call(() => core.dismissChange(accountId, operationId)),
  retryChange: (accountId, operationId) => call(() => core.retryChange(accountId, operationId)),
  // No text is indexed in the browser: the core finds only what the filters
  // (and the operators typed in the text) select among the stored mail; the
  // UI adds the server's results for the text.
  searchLocal: (accountId, text, filters) =>
    call(() => core.searchLocal(accountId, text, filters ? JSON.stringify(filters) : undefined)),
  // The web client offers no scope across accounts (D68); several targets
  // are searched one at a time and merged as the desktop core does.
  searchLocalIn: async (targets, text, filters) => {
    const rows: EmailRow[] = [];
    for (const t of targets) {
      const found = await call<EmailRow[]>(() =>
        core.searchLocal(t.accountId, text, JSON.stringify({ ...filters, mailboxId: t.mailboxId })),
      );
      rows.push(...found.map((r) => ({ ...r, accountId: t.accountId })));
    }
    rows.sort((x, y) => (y.receivedAt ?? 0) - (x.receivedAt ?? 0));
    return rows.slice(0, 200);
  },
  searchServer: (accountId, text, filters) =>
    call(() => core.searchServer(accountId, text, filters ? JSON.stringify(filters) : undefined)),
  createMailbox: (accountId, name, parentId) =>
    call(() => core.createMailbox(accountId, name, parentId ?? undefined)),
  renameMailbox: (mailboxId, name) => call(() => core.renameMailbox(mailboxId, name)),
  moveMailbox: (mailboxId, parentId) => call(() => core.moveMailbox(mailboxId, parentId ?? undefined)),
  folderDeletion: (mailboxId) => call(() => core.folderDeletion(mailboxId)),
  deleteMailbox: (mailboxId) => call(() => core.deleteMailbox(mailboxId)),
  markMailboxRead: (mailboxId) => call(() => core.markMailboxRead(mailboxId)),
  emptyMailbox: (mailboxId) => call(() => core.emptyMailbox(mailboxId)),
  markJunk: (emailId, fromMailboxId, junk) => call(() => core.markJunk(emailId, fromMailboxId ?? undefined, junk)),
  // The page opens in a new tab with no opener or referrer; one-click is
  // never offered on the web (card ux-59).
  unsubscribe: (emailId, kind, domain) =>
    call<{ open?: string }>(() => core.unsubscribe(emailId, kind, domain)).then((answer) => {
      if (answer?.open?.startsWith("https://")) window.open(answer.open, "_blank", "noopener,noreferrer");
    }),
  blockSender: (accountId, address) => call(() => core.blockSender(accountId, address)),
  unblockSender: (accountId, address) => call(() => core.unblockSender(accountId, address)),
  loadOlder: (mailboxId) => call(() => core.loadOlder(mailboxId)),
  getAutoReplies: (accountId) => call(() => core.getAutoReplies(accountId)),
  setAutoReplies: (accountId, fields) => call(() => core.setAutoReplies(accountId, JSON.stringify(fields))),
  dismissAutoRepliesFailure: (accountId) => call(() => core.dismissAutoRepliesFailure(accountId)),
  getSignatureState: (accountId) => call(() => core.getSignatureState(accountId)),
  setSignature: (accountId, identityId, html, reply) =>
    call(() => core.setSignature(accountId, identityId, html, reply ? JSON.stringify(reply) : undefined)),
  dismissSignatureFailure: (accountId) => call(() => core.dismissSignatureFailure(accountId)),
  getTemplates: (accountId) => call(() => core.getTemplates(accountId)),
  saveTemplate: (accountId, templateId, input) =>
    call(() => core.saveTemplate(accountId, templateId ?? undefined, JSON.stringify(input))),
  deleteTemplate: (templateId) => call(() => core.deleteTemplate(templateId)),
  dismissTemplateFailure: (accountId) => call(() => core.dismissTemplateFailure(accountId)),
  exportTemplate: async (templateId) => {
    await ready;
    try {
      const out = core.exportTemplate(templateId);
      download(out.name, out.data, "message/rfc822");
      return out.name;
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  importTemplates: async (accountId) => {
    // The picker must open before anything is awaited (see pickFiles).
    const files = await pickFiles();
    if (files.length === 0) return null;
    await ready;
    let imported = 0;
    let skipped = 0;
    for (const file of files) {
      const done = await call<ImportedTemplates>(() => core.importTemplate(accountId, file.data));
      imported += done.imported;
      skipped += done.skipped;
    }
    return { imported, skipped };
  },
  getRules: (accountId) => call(() => core.getRules(accountId)),
  setRules: (accountId, base, expected, rows, replaceReserved) =>
    call(() => core.setRules(accountId, base, expected ?? undefined, JSON.stringify({ rows }), replaceReserved)),
  dismissRulesFailure: (accountId) => call(() => core.dismissRulesFailure(accountId)),
  countRuleMatches: (mailboxId, rule) => call(() => core.countRuleMatches(mailboxId, JSON.stringify(rule))),
  runRuleNow: (mailboxId, rule) => call(() => core.runRuleNow(mailboxId, JSON.stringify(rule))),
  // The web client has no IMAP accounts, so no rules that run on this computer (card p5-14).
  runLocalRules: () => Promise.reject(new Error("Run rules now is not available in the web client.")),
  deleteKeptRules: () => Promise.reject(new Error("Not available in the web client.")),
  onRulesSorted: () => Promise.resolve(() => {}),
  onRulesProgress: () => Promise.resolve(() => {}),
  // Push and its fallback sync by themselves (card p4-11).
  onSyncError: async (handler) => {
    await ready;
    core.setSyncErrorHandler((text) => {
      const event = parseSyncError(text);
      if (event) handler(event);
    });
    return () => core.setSyncErrorHandler(null);
  },
  // A web sync always covers mail, calendars and contacts, so push is
  // announced through onMailChanged (see onPimChanged in types.ts).
  onPimChanged: () => Promise.resolve(() => {}),
  // The web client downloads nothing in the background (D49, slice 5): the
  // open folder is listed one page at a time through loadOlder as the list
  // is scrolled.
  focusMailbox: () => Promise.resolve(),
  onMailCoverage: () => Promise.resolve(() => {}),
  offlineMail: () => Promise.resolve(null),
  setBodyPolicy: () => Promise.resolve(),
  // The web client has no background download (D49), so no speed.
  setDownloadSpeed: () => Promise.resolve(),
  onMailChanged: async (handler) => {
    await ready;
    core.setMailChangedHandler(handler);
    return () => core.setMailChangedHandler(null);
  },
  saveAttachment: async (emailId, index) => {
    await ready;
    let file;
    try {
      file = await core.fetchAttachment(emailId, index);
    } catch (e) {
      throw new Error(typeof e === "string" ? e : String(e));
    }
    return download(file.name, file.data);
  },
  saveAllAttachments: async (emailId, indexes) => {
    await ready;
    const failed: { name: string; reason: string }[] = [];
    let saved = 0;
    for (const index of indexes) {
      try {
        const file = await core.fetchAttachment(emailId, index);
        download(file.name, file.data);
        saved += 1;
      } catch (e) {
        failed.push({ name: `attachment ${index + 1}`, reason: typeof e === "string" ? e : String(e) });
      }
    }
    return { folder: null, saved, failed };
  },
  attachmentData: async (emailId, index) => {
    await ready;
    try {
      return (await core.fetchAttachment(emailId, index)).data;
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  eventAttachmentData: async (eventId, key) => {
    await ready;
    try {
      return await core.eventAttachmentData(eventId, key);
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  saveEventAttachment: async (eventId, key, name) => {
    await ready;
    let data;
    try {
      data = await core.eventAttachmentData(eventId, key);
    } catch (e) {
      throw toBridgeError(e);
    }
    return download(name, data);
  },
  showsOfficeFiles: false,
  openOfficeFile: () => Promise.reject(new Error("The web client does not show this kind of file.")),
  saveDraftAttachment: () => Promise.reject(new Error("The web client does not save files of a draft.")),
  muteConversation: (emailId, muted) => call(() => core.muteConversation(emailId, muted)),
  snoozeEmail: (emailId, mailboxId, until, conversation) =>
    call(() => core.snoozeEmail(emailId, mailboxId ?? undefined, until, conversation)),
  unsnoozeEmail: (emailId) => call(() => core.unsnoozeEmail(emailId)),
  wakeSnoozed: () => call(() => core.wakeSnoozed()),
  pinEmail: (emailId, mailboxId, pinned, conversation) =>
    call(() => core.pinEmail(emailId, mailboxId ?? undefined, pinned, conversation)),
  contactPhotos: (addresses) => call(() => core.contactPhotos(JSON.stringify(addresses))),
  printPage: async () => {
    window.print();
  },
  saveEml: async (emailId) => {
    await ready;
    try {
      const file = await core.fetchRaw(emailId);
      return download(file.name, file.data, "message/rfc822");
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  // A page cannot start a drag of files out of the browser; Save as does the job.
  canDragOut: false,
  backfillOnScroll: true,
  dragMessages: () => Promise.reject(new Error("Dragging messages out is available in the desktop app.")),
  dragAttachment: () => Promise.reject(new Error("Dragging attachments out is available in the desktop app.")),
  openEmlFile: async () => {
    const file = await pickEml();
    if (!file) return null;
    await ready;
    return openEmlBytes(file.name, new Uint8Array(await file.arrayBuffer()));
  },
  onFileDrop: (handler) => {
    // Depth of nested dragenter/dragleave pairs, so the overlay does not flicker.
    let depth = 0;
    const over = (e: DragEvent) => {
      if (!carriesFiles(e)) return;
      e.preventDefault();
      if (e.type === "dragenter" && depth++ === 0) handler({ type: "over" });
    };
    const leave = (e: DragEvent) => {
      if (!carriesFiles(e)) return;
      if (--depth <= 0) {
        depth = 0;
        handler({ type: "leave" });
      }
    };
    const drop = async (e: DragEvent) => {
      if (!carriesFiles(e)) return;
      e.preventDefault();
      depth = 0;
      handler({ type: "leave" });
      const files = Array.from(e.dataTransfer?.files ?? []);
      const file = files.find((f) => /\.eml$/i.test(f.name));
      if (!file) {
        if (files.length > 0) {
          handler({ type: "error", message: "NoMailer opens message files with the extension .eml." });
        }
        return;
      }
      try {
        await ready;
        handler({ type: "opened", file: await openEmlBytes(file.name, new Uint8Array(await file.arrayBuffer())) });
      } catch (err) {
        handler({ type: "error", message: toBridgeError(err).message });
      }
    };
    window.addEventListener("dragenter", over);
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return Promise.resolve(() => {
      window.removeEventListener("dragenter", over);
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    });
  },
  // The page receives these drops itself (HTML5 drag and drop).
  onPictureDrop: () => Promise.resolve(() => undefined),
  onAttachmentDrop: () => Promise.resolve(() => undefined),
  renderEml: async (token, showImages) => {
    const file = openedEml(token);
    return call<Message>(() => core.renderRaw(file.data, showImages, textLinksOn()));
  },
  saveEmlAttachment: async (token, index) => {
    const file = openedEml(token);
    await ready;
    try {
      const out = core.rawAttachment(file.data, index);
      return download(out.name, out.data);
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  saveEmlCopy: async (token) => {
    const file = openedEml(token);
    return download(file.name, file.data, "message/rfc822");
  },
  closeEml: async (token) => {
    emlFiles.delete(token);
  },
  importEml: async (token, mailboxId) => {
    const file = openedEml(token);
    const outcome = await call<"imported" | "exists">(() => core.importMessage(mailboxId, file.data));
    return { outcome, message: null };
  },
  // Local mail exists only on desktop (card ux-41, D51).
  uploadLocalFolder: notYet("Uploading mail from this computer"),
  uploadLocalEmails: notYet("Uploading mail from this computer"),
  copyFolderToAccount: notYet("Copying a folder to another account"),
  removeLocalDuplicates: notYet("Uploading mail from this computer"),
  exportContacts: async (accountId, addressBookId, contactIds) => {
    await ready;
    try {
      const out = core.exportContacts(accountId, addressBookId ?? undefined, contactIds ?? undefined);
      download(out.name, out.text, "text/vcard;charset=utf-8");
      return { name: out.name, count: out.count };
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  exportCalendar: async (accountId, calendarId) => {
    await ready;
    try {
      const out = core.exportCalendar(accountId, calendarId ?? undefined);
      download(out.name, out.data, "text/calendar;charset=utf-8");
      return { name: out.name, count: out.count };
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  exportMailbox: async (mailboxId) => {
    await ready;
    if (exportRunning) throw new Error("Another export is running. Wait for it to finish.");
    const { name, total } = core.mboxInfo(mailboxId);
    exportRunning = true;
    exportCancelled = false;
    const send = (p: Partial<ExportProgress> & Pick<ExportProgress, "state" | "done" | "skipped">) => {
      for (const h of exportHandlers) h({ mailboxId, total, name: null, error: null, ...p });
    };
    // The file is built in memory as the messages arrive; the dialog warns beyond 200 MB.
    void (async () => {
      const parts: Uint8Array[] = [];
      let done = 0;
      let skipped = 0;
      try {
        send({ state: "running", done, skipped });
        for (let offset = 0; ; ) {
          const page = await call<EmailRow[]>(() => core.listEmails(mailboxId, offset, 200, undefined));
          if (page.length === 0) break;
          offset += page.length;
          for (const row of page) {
            if (exportCancelled) {
              send({ state: "cancelled", done, skipped });
              return;
            }
            const entry = await core.mboxEntry(row.id, row.from[0]?.email ?? "", row.receivedAt ?? 0);
            if (entry) {
              parts.push(entry);
              done++;
            } else {
              skipped++;
            }
            if ((done + skipped) % 10 === 0) send({ state: "running", done, skipped });
          }
        }
        download(name, new Blob(parts as BlobPart[]) as unknown as Uint8Array, "application/mbox");
        send({ state: "done", done, skipped, name });
      } catch (e) {
        send({ state: "failed", done, skipped, error: toBridgeError(e).message });
      } finally {
        exportRunning = false;
      }
    })();
    return name;
  },
  cancelExport: async () => {
    exportCancelled = true;
  },
  onExportProgress: (handler) => subscribe(exportHandlers, handler),
  // A second tab has no access to this tab's store, so there is no window of
  // its own: the reading pane is the viewer.
  hasMessageWindow: false,
  openMessageWindow: () => Promise.reject(new Error("The web client shows a message in the reading pane.")),
  closeMessageWindow: async () => {},
  listDraftAttachments: (draftId) => call(() => core.listDraftAttachments(draftId)),
  draftAttachmentData: async (draftId, attachmentId) => {
    await ready;
    try {
      return core.draftAttachmentData(draftId, attachmentId);
    } catch (e) {
      throw toBridgeError(e);
    }
  },
  attachFiles: async (draftId) => {
    // The picker must open before anything is awaited (see pickFiles).
    const files = await pickFiles();
    await ready;
    let list: DraftAttachment[] = await call(() => core.listDraftAttachments(draftId));
    // The core refuses a file the account's server would refuse and says
    // which limit applies (card p4-20).
    for (const file of files) {
      list = await call(() => core.addAttachment(draftId, file.name, file.data));
    }
    return list;
  },
  attachImage: async (draftId, name, data) => {
    await ready;
    return call(() => core.addAttachment(draftId, name, data));
  },
  attachFileData: async (draftId, name, data) => {
    await ready;
    return call(() => core.addAttachment(draftId, name, data));
  },
  oauth: {
    signIn: () => oauth.begin(),
    resume: async () => {
      const name = await oauth.resume();
      if (name === null) return null;
      // The server is the one that serves this page.
      const account = await call<Account>(() => core.addAccountOauth(window.location.origin, name));
      oauthAccounts.add(account.id);
      return account;
    },
    hasAccount: () => oauthAccounts.size > 0,
    signedIn: () => oauth.signedIn(),
    signOut: async () => {
      // The tokens go first, so nothing can be renewed while the accounts are removed.
      await oauth.signOut();
      for (const id of oauthAccounts) await call(() => core.removeAccount(id));
      oauthAccounts.clear();
    },
  },
  hasComposerWindow: false,
  framesOpenMailAddresses: false,
  openComposer: notYet("The composer window"),
  closeComposer: notYet("The composer window"),
  onComposerCloseRequested: () => Promise.resolve(() => {}),
  onComposerClosed: () => Promise.resolve(() => {}),
  removeAttachment: (draftId, attachmentId) =>
    call(() => core.removeAttachment(draftId, attachmentId)),
  // PST import is desktop only (architecture document, "P2: PST import").
  importPickPst: notYet("Importing data files"),
  importStart: notYet("Importing data files"),
  importJobs: () => Promise.resolve([]),
  importStop: notYet("Importing data files"),
  importResume: notYet("Importing data files"),
  importDiscard: notYet("Importing data files"),
  importReport: notYet("Importing data files"),
  importPimPick: notYet("Importing calendars and contacts from files"),
  importPimPreview: notYet("Importing calendars and contacts from files"),
  importPimRun: notYet("Importing calendars and contacts from files"),
  onImportProgress: () => Promise.resolve(() => {}),
  // Settings are a dialog of the page (D28); the main view mounts it and
  // hears its changes directly, so these have nothing to reach.
  settings: {
    window: false,
    hiddenPages: ["general", "notifications", "privacy", "import"],
    hidden: ["rename-account", "default-account", "updates", "licences", "account-settings"],
    passwordsKept: "memory",
  },
  openSettings: () => Promise.resolve(),
  onSettingsPage: () => Promise.resolve(() => {}),
  settingsChanged: () => Promise.resolve(),
  onSettingsChanged: () => Promise.resolve(() => {}),
  // The browser has no menu bar of ours.
  onMenuCommand: () => Promise.resolve(() => {}),
  setMenuState: () => Promise.resolve(),
  windowReady: () => Promise.resolve(),
  openLicences: notYet("The licence notices"),
  openLink: (url) => {
    // Only secure addresses, in a new tab without a way back to this one.
    if (!isHttps(url)) return Promise.reject(new Error("Only secure web addresses (https) can be opened."));
    window.open(url, "_blank", "noopener,noreferrer");
    return Promise.resolve();
  },
  // The page has no navigation policy for its frames, so only a click it can
  // cancel itself comes here: in a text message (card ux-140), and in a frame
  // where the browser runs the page's listeners (Chromium, card ux-102).
  followFrameLink: (href) => {
    const id = warningId(href);
    if (id !== null) for (const ask of mailLinkHandlers) ask(id);
    else if (/^https?:\/\//i.test(href)) window.open(href, "_blank", "noopener,noreferrer");
    else if (/^mailto:/i.test(href)) for (const write of mailAddressHandlers) write(href);
    return Promise.resolve();
  },
  onMailLink: (handler) => {
    mailLinkHandlers.add(handler);
    return Promise.resolve(() => void mailLinkHandlers.delete(handler));
  },
  onMailAddress: (handler) => {
    mailAddressHandlers.add(handler);
    return Promise.resolve(() => void mailAddressHandlers.delete(handler));
  },
  openMailAddress: (address) => {
    if (!/^mailto:/i.test(address)) return Promise.reject(new Error("Only an email address can be opened."));
    window.location.href = address;
    return Promise.resolve();
  },
  openMailLink: (url) => {
    if (!/^https?:\/\//i.test(url)) return Promise.reject(new Error("Only web addresses can be opened."));
    window.open(url, "_blank", "noopener,noreferrer");
    return Promise.resolve();
  },
  logUiError: (line) => call<null>(() => core.logUiError(line)).then(() => undefined),
  openDevtools: notYet("Opening the developer tools"),
  // A page cannot open the system's emoji picker; the composer names its key.
  showCharacterPalette: async () => false,
  getUpdateState: () =>
    Promise.resolve({ version: "web", channel: "stable", channels: ["stable"], configured: false }),
  setUpdateChannel: notYet("Updates"),
  checkForUpdate: notYet("Updates"),
  installUpdate: notYet("Updates"),
  onUpdateProgress: () => Promise.resolve(() => {}),
  calendar: {
    available: true,
    listCalendars: (accountId) => call(() => core.listCalendars(accountId)),
    setCalendarColor: (calendarId, color) => call(() => core.setCalendarColor(calendarId, color)),
    // Reminders show in the page while the tab is open; there is no window
    // and nothing runs when the tab is closed ("P4: reminders in the web
    // client" in docs/02-architecture.md).
    reminders: {
      inPage: true,
      list: () => call(() => core.listReminders(browserZone())),
      dismiss: async (items) => {
        await call(() => core.dismissReminders(JSON.stringify(items)));
        fire(reminderChanged);
      },
      snooze: async (items) => {
        await call(() => core.snoozeReminders(JSON.stringify(items)));
        fire(reminderChanged);
      },
      openItem: (item) => {
        for (const h of reminderOpen) h(item.eventId, item.recurrenceId, item.emailId);
        return Promise.resolve();
      },
      show: async () => {
        const due = await call<unknown[]>(() => core.listReminders(browserZone()));
        if (due.length > 0) fire(reminderShow);
        return due.length;
      },
      onChanged: (h) => subscribe(reminderChanged, h),
      onOpenItem: (h) => subscribe(reminderOpen, h),
      onShow: (h) => subscribe(reminderShow, h),
    },
    listOccurrences: (accountId, from, until, zone) =>
      call(() => core.listOccurrences(accountId, from, until, zone)),
    loadEvent: (eventId, recurrenceId) => call(() => core.loadEvent(eventId, recurrenceId ?? undefined)),
    createEvent: (accountId, calendarId, fields, notify) =>
      call(() => core.createEvent(accountId, calendarId, JSON.stringify(fields), notify ?? undefined)),
    updateEvent: (eventId, recurrenceId, scope, fields, calendarId, notify) =>
      call(() =>
        core.updateEvent(
          eventId,
          recurrenceId ?? undefined,
          scope,
          JSON.stringify(fields),
          calendarId ?? undefined,
          notify ?? undefined,
        ),
      ),
    moveEvent: (eventId, recurrenceId, deltaSeconds, notify) =>
      call(() => core.moveEvent(eventId, recurrenceId ?? undefined, deltaSeconds, notify ?? undefined)),
    deleteEvent: (eventId, recurrenceId, scope, notify) =>
      call(() => core.deleteEvent(eventId, recurrenceId ?? undefined, scope, notify ?? undefined)),
    loadInvitation: (emailId, zone) => call(() => core.loadInvitation(emailId, zone)),
    respondInvitation: (emailId, response) => call(() => core.respondInvitation(emailId, response)),
    // Replies, proposals, invitations and free/busy are the core's, as on the
    // desktop; whether a server sends invitations is the calendar's
    // `canSchedule` (the capability, not the protocol).
    scheduling: true,
    proposeTime: async (emailId, start, end) => {
      await call(() => core.proposeTime(emailId, start, end));
    },
    lookupAvailability: (accountId, addresses, from, until, zone, excludeEventId) =>
      call(() =>
        core.lookupAvailability(
          accountId,
          JSON.stringify(addresses),
          from,
          until,
          zone,
          excludeEventId ?? undefined,
        ),
      ),
  },
  folderShares: (mailboxId) => call(() => core.folderShares(mailboxId)),
  collectionShares: (collectionId) => call(() => core.collectionShares(collectionId)),
  shareFolder: (mailboxId, principalId, preset) =>
    call(() => core.shareFolder(mailboxId, principalId, preset ?? undefined)),
  shareCollection: (collectionId, principalId, preset) =>
    call(() => core.shareCollection(collectionId, principalId, preset ?? undefined)),
  searchPrincipals: (accountId, text) => call(() => core.searchPrincipals(accountId, text)),
  directoryList: (accountId) => call(() => core.directoryList(accountId)),
  refreshDirectory: (accountId) => call(() => core.refreshDirectory(accountId)),
  sharedWithMe: (accountId) => call(() => core.sharedWithMe(accountId)),
  listAddressBooks: (accountId) => call(() => core.listAddressBooks(accountId)),
  listContacts: (accountId, bookId, query) => call(() => core.listContacts(accountId, bookId, query)),
  getContact: (contactId) => call(() => core.getContact(contactId)),
  findContact: (accountId, email) => call(() => core.findContact(accountId, email)),
  createContact: (accountId, bookId, input) =>
    call(() => core.createContact(accountId, bookId, JSON.stringify(input))),
  updateContact: (contactId, input) => call(() => core.updateContact(contactId, JSON.stringify(input))),
  deleteContact: (contactId) => call(() => core.deleteContact(contactId)),
  createGroup: (accountId, bookId, name) => call(() => core.createGroup(accountId, bookId, name)),
  renameGroup: (groupId, name) => call(() => core.renameGroup(groupId, name)),
  setGroupMembers: (groupId, memberIds) => call(() => core.setGroupMembers(groupId, new Float64Array(memberIds))),
  dismissSuggestion: (accountId, email) => call(() => core.dismissSuggestion(accountId, email)),
  suggestRecipients: (accountId, query) => call(() => core.suggestRecipients(accountId, query)),
  contactRecentMail: (contactId, limit) => call(() => core.contactRecentMail(contactId, limit)),
  contactUpcomingEvents: (contactId, zone, limit) => call(() => core.contactUpcomingEvents(contactId, zone, limit)),
  searchPim: (accountId, query, zone) => call(() => core.searchPim(accountId, query, zone)),
};
