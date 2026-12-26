import type { CalendarBridge } from "./calendar";

export type * from "./calendar";

/**
 * The only way the UI reaches the core. Each shell supplies an
 * implementation: the desktop shell through Tauri commands, the web shell
 * through the core compiled to WebAssembly.
 *
 * Ids are local ids issued by the store; the UI never sees server ids.
 * Every query reads the local store only. `addAccount`, `syncAccount`,
 * `loadMessage`, `createReply`, `searchServer` and `loadOlder` may reach
 * the server. Writes (saving, sending, discarding, read state, flags,
 * moving, deleting) are applied to the store and queued by the core, and
 * return at once.
 */
/** What a clicked new-mail notification opens (card ux-49): local ids. */
export interface OpenTarget {
  accountId: number;
  mailboxId: number;
  emailId: number | null;
}

/** An attachment to show in a window of its own, by where it is attached (card ux-142). */
export type OfficeFile =
  | { kind: "message"; emailId: number; index: number }
  | { kind: "eml"; token: string; index: number }
  | { kind: "event"; eventId: number; key: string }
  | { kind: "draft"; draftId: number; attachmentId: number };

export interface CoreBridge {
  /** Version of the core the UI is talking to. */
  coreVersion(): Promise<string>;
  listAccounts(): Promise<Account[]>;
  /**
   * Looks for the JMAP server of an email address. No password is sent;
   * rejects with an explanation, listing what was tried, when none is found.
   */
  discoverServer(email: string): Promise<DiscoveredServer>;
  /** Checks the server address and credentials, then stores the account. */
  addAccount(server: string, username: string, password: string): Promise<Account>;
  /**
   * The shell offers calendar subscriptions (card l-01, D59): the desktop
   * app. A browser can read a published calendar only when its server
   * allows cross-origin reads, so the web client does not.
   */
  readonly offersSubscriptions: boolean;
  /**
   * Fetches a published calendar's address (`https:` or `webcal:`) once and
   * says what it holds; nothing is saved. Rejects with a `BridgeError` that
   * says why it cannot be subscribed to.
   */
  previewSubscription(address: string): Promise<SubscriptionPreview>;
  /**
   * Subscribes: fetches the address again, stores an account without mail
   * with this name and colour (1 to 8, or null for the next free one), and
   * fills its read-only calendar. Nothing is saved when the fetch fails.
   */
  addSubscription(address: string, name: string, colour: number | null): Promise<Account>;
  /** Changes a subscription's address after a test fetch, then refreshes it. */
  changeSubscriptionAddress(accountId: number, address: string): Promise<SubscriptionPreview>;
  /** Refresh now: fetches a subscription, or a CalDAV and CardDAV account, at once. Rejects with a `BridgeError`. */
  refreshSubscription(accountId: number): Promise<SyncReport>;
  /**
   * The shell offers CalDAV and CardDAV accounts (card p5-15, D83): the
   * desktop app.
   */
  readonly offersDav: boolean;
  /**
   * Looks for calendars and contacts from an address, or at a server URL
   * (`url`, `https:` only); sends no password and saves nothing. Rejects
   * with a `BridgeError` for an address or URL that cannot be used.
   */
  discoverDav(address: string, url: string | null): Promise<DavDiscovery>;
  /**
   * Adds a CalDAV and CardDAV account after the user chose Add: the password
   * goes only to the hosts shown, the account is stored and its calendars
   * and contacts are filled. Rejects with a `BridgeError`; nothing is saved
   * then.
   */
  addDavAccount(request: NewDavAccount): Promise<Account>;
  /** A paired CalDAV and CardDAV account uses, or stops using, its mail account's password (card p5-15). */
  setDavSamePassword(accountId: number, same: boolean): Promise<void>;
  /**
   * Pairs a CalDAV and CardDAV account with one of the user's mail accounts,
   * or ends its pairing with `mailId` null (card ux-82). With
   * `samePassword`, the mail account's password is tried on the account's
   * servers first and copied into its own keychain item only when accepted.
   * Rejects with a `BridgeError`; nothing is stored then.
   */
  setDavPairing(accountId: number, mailId: number | null, samePassword: boolean): Promise<void>;
  /**
   * Tests a CalDAV and CardDAV account's servers as edited, with its stored
   * password, and with `save` stores them once they answer. Rejects with a
   * `BridgeError`; nothing is stored then.
   */
  changeDavServers(accountId: number, calendars: string | null, contacts: string | null, save: boolean): Promise<DavServerCheck>;
  /** Check against published settings: the servers the address publishes now. Changes nothing. */
  repairDav(accountId: number): Promise<DavServerCheck>;
  /** The refresh state of the CalDAV and CardDAV accounts that have one in this app run (card p5-15). */
  davSyncStates(): Promise<DavSyncState[]>;
  /**
   * Creates a calendar (with a colour) or an address book on the account's
   * server through the operation queue (card ux-80). Listed at once with
   * `creating`; resolves with its id. Rejects for a name that cannot be used.
   */
  createCollection(accountId: number, kind: "calendar" | "contacts", name: string, color: string | null): Promise<number>;
  /** The account's creates of calendars and address books the server refused (card ux-80). */
  listRefusedCreates(accountId: number): Promise<RefusedCreate[]>;
  /** Try again for a refused create: queues the same calendar or address book again. */
  retryCreateCollection(accountId: number, operationId: number): Promise<number>;
  /**
   * The Calendar or Contacts module opened: refreshes the CalDAV and CardDAV
   * accounts of that kind last refreshed more than five minutes ago (D83).
   * Resolves with their ids once they are done; `onDavSync` and
   * `onPimChanged` report the progress and the result.
   */
  syncPimOnOpen(kind: "calendar" | "contacts"): Promise<number[]>;
  /** Calls `handler` when a CalDAV and CardDAV account's refresh starts or ends (card p5-15). */
  onDavSync(handler: (state: DavSyncState) => void): Promise<() => void>;
  /**
   * The shell can add IMAP accounts (the desktop app; browsers cannot open
   * connections to mail servers).
   */
  readonly offersImap: boolean;
  /**
   * Checks an IMAP account with its IMAP server (login) and its SMTP server
   * (sign-in only), then stores it. `username` may be empty for the email
   * address. Rejects where `offersImap` is false.
   */
  addImapAccount(
    servers: ImapServers,
    email: string,
    username: string,
    password: string,
  ): Promise<Account>;
  /**
   * Checks a POP3 account with its POP3 server (login) and its SMTP server
   * (sign-in only), then stores it. `username` may be empty for the email
   * address. Rejects where `offersImap` is false (no raw connections).
   */
  addPop3Account(
    servers: Pop3Servers,
    email: string,
    username: string,
    password: string,
  ): Promise<Account>;
  /**
   * Removes an account with its local mail, drafts, queued changes and saved
   * password. The server is not contacted. Ask the user first.
   */
  removeAccount(accountId: number): Promise<void>;
  /** Whether new Inbox mail raises a system notification. */
  getNotifications(): Promise<boolean>;
  setNotifications(enabled: boolean): Promise<void>;
  /** Changes an account's display name (a label on this computer only). */
  renameAccount(accountId: number, name: string): Promise<void>;
  /**
   * Records the order of the user's own accounts (card ux-38, D50), a
   * preference of this device; `listAccounts` returns them in it, each
   * followed by nothing else (linked accounts are placed by the UI).
   */
  setAccountOrder(accountIds: number[]): Promise<void>;
  /** Sets an account's colour, 1 to 8; null gives it the first colour no other account uses. A local preference (D50). */
  setAccountColour(accountId: number, colour: number | null): Promise<void>;
  /** Shows or hides an account in the folder pane (card ux-42, slice 7, D88). A local preference of the device; the account still syncs, counts in the unified views and keeps its rail icon. */
  setAccountInPane(accountId: number, inPane: boolean): Promise<void>;
  /**
   * Replaces the account's saved password: signs in to the account's
   * servers with it first and stores it only when they accept it. Rejects
   * with a `BridgeError` (kind `auth` when the server refused it) and
   * changes nothing otherwise. Mail and queued changes are kept.
   */
  updatePassword(accountId: number, password: string): Promise<void>;
  /**
   * Starts an OAuth sign-in (card ux-62, D84): opens the provider's page in
   * the system browser and waits on the loopback interface. Only one runs
   * at a time; a new one cancels the old. Rejects with a `BridgeError` when
   * the browser cannot be opened. Desktop only.
   */
  startOAuthSignIn(target: OAuthTarget): Promise<void>;
  /** Opens the same page again (the user closed the tab). */
  reopenOAuthSignIn(): Promise<void>;
  /** Cancels the running sign-in, if any; nothing is stored. */
  cancelOAuthSignIn(): Promise<void>;
  /**
   * Resolves when the browser came back and the code was redeemed (or with
   * the problem). Tokens never reach the UI.
   */
  waitOAuthSignIn(): Promise<OAuthStep>;
  /**
   * Checks the mailbox (IMAP, then SMTP) with the new token and stores the
   * account, or for `accountId` replaces its sign-in and makes waiting
   * changes due.
   */
  finishOAuthSignIn(options?: OAuthFinishOptions): Promise<OAuthFinish>;
  /**
   * The account's connection settings for "Change account settings…" (card
   * ux-41, D51), split into the form's fields by the shell, and the server
   * types the account may change to. Never the password. Desktop only: the
   * web client lists `"account-settings"` in `settings.hidden`.
   */
  accountSettings(accountId: number): Promise<AccountSettingsForm>;
  /**
   * Signs in to every server with `settings` (and `password`, or the saved
   * one when it is null or empty) and decides whether they reach the same
   * mailbox. Writes nothing. Rejects with a `BridgeError` only when the test
   * could not run; a refused sign-in is a row of the report.
   */
  testAccountSettings(
    accountId: number,
    settings: ConnectionSettings,
    password: string | null,
  ): Promise<SettingsTestReport>;
  /**
   * Repair (card ux-41, slice 2): looks up the settings the account's email
   * domain publishes, without credentials, while signing in with the current
   * settings, and compares the two. Writes nothing. Rejects with a
   * `BridgeError` only when it could not run (no address to look up, no saved
   * password); a refused sign-in or nothing found is part of the report.
   */
  repairAccount(accountId: number): Promise<RepairReport>;
  /**
   * Tests `settings` again and saves them when every server signed in and
   * the mailbox is the same; the account then reconnects without
   * downloading anything again. `saved` is false, with the report saying
   * why, otherwise.
   */
  changeAccountSettings(
    accountId: number,
    settings: ConnectionSettings,
    password: string | null,
    choices?: SaveChoices,
  ): Promise<SettingsSaveOutcome>;
  /**
   * The account's mail on this computer, its duplicates on the server and
   * the changes a switch to a moved mailbox held (card ux-41, D51).
   * Desktop only.
   */
  localMailStatus(accountId: number): Promise<LocalMailStatus>;
  /** Forgets the held changes whose message never reached the new server. */
  dismissDroppedChanges(accountId: number): Promise<void>;
  /** Chooses the account new messages are sent from. */
  setDefaultAccount(accountId: number): Promise<void>;
  /** The remote-image policy and the senders and domains allowed to show images. */
  getPrivacy(): Promise<Privacy>;
  setRemoteImages(policy: RemoteImagesPolicy): Promise<void>;
  /** Adds a sender to the list; the address is stored in lower case. */
  allowImagesFrom(email: string): Promise<void>;
  removeAllowedSender(email: string): Promise<void>;
  /** Adds a sender's exact domain; refused for a public mail provider (D52). */
  allowImagesFromDomain(domain: string): Promise<void>;
  removeAllowedDomain(domain: string): Promise<void>;
  /** Per account, the folders and which of them raise a notification; the Dock badge setting. */
  getNotifySettings(): Promise<NotifySettings>;
  setNotifyFolders(accountId: number, folderIds: number[]): Promise<void>;
  setDockBadge(enabled: boolean): Promise<void>;
  /** The tray icon's two switches (card ux-107, D102), and where the platform puts the icon. */
  getTraySettings(): Promise<TraySettings>;
  /** Changes them; the icon follows at once, and with `shown` off closing the window quits again. */
  setTraySettings(shown: boolean, details: boolean): Promise<void>;
  /**
   * The problem report exactly as it would be saved: counts, versions and
   * recent log lines, with addresses, host names and secrets removed. Show it
   * to the user before `saveProblemReport`.
   */
  previewProblemReport(): Promise<string>;
  /**
   * Asks where to save `text` (the previewed report) and writes it. Resolves
   * with the file name, or null when the user cancelled. From Report a
   * problem (card ux-127), `about` and `description` are written above the
   * report; the shell redacts all of it.
   */
  saveProblemReport(text: string, about?: ProblemChoice | null, description?: string): Promise<string | null>;
  /** Settings, Diagnostics, "Support contact" (card ux-127, D104): one address, or "" for none. */
  supportContact(): Promise<string>;
  /** Stores it; rejects anything but one email address, and stores nothing then. "" clears it. */
  setSupportContact(address: string): Promise<void>;
  /**
   * Builds the message to the support contact and queues it for sending
   * from `message.accountId` like any message (Outbox, copy in Sent). The
   * shell redacts the report once more. Resolves with the draft id.
   */
  sendProblemReport(message: ProblemReportMessage): Promise<number>;
  /** From the Settings window: shows the main window and opens Report a problem there. Desktop only. */
  openReportProblem?(): Promise<void>;
  listMailboxes(accountId: number): Promise<Mailbox[]>;
  /** A page of a mailbox's messages in the order of `sort` (newest first without it). */
  listEmails(mailboxId: number, offset: number, limit: number, sort?: ListSort): Promise<EmailRow[]>;
  /**
   * A page of a folder's conversations: one row per conversation that has a
   * message in the folder (see `EmailRow.count`), in the order of `sort`
   * (newest first without it), each key read from the row's own message
   * (card ux-19, D69). `read`, when given, replaces `sort.read`.
   */
  listConversations(mailboxId: number, offset: number, limit: number, read?: ReadFilter, sort?: ListSort): Promise<EmailRow[]>;
  /** Every stored message of the conversation of `emailId`, oldest first. */
  listConversation(emailId: number): Promise<EmailRow[]>;
  /**
   * The shell offers the unified views (card ux-38, D50): false for the web
   * client, which stores only the open folder (D49), so a view would show
   * partial results.
   */
  readonly unifiedViews: boolean;
  /** The shell copies folders between accounts (card ux-61, D66): false for the web client. */
  readonly copyFolders: boolean;
  /**
   * A page of a unified view over `accountIds` in the order of `sort`
   * (newest first without it); each row carries its `accountId`. Rejects
   * where `unifiedViews` is false.
   */
  listViewEmails(view: UnifiedViewName, accountIds: number[], offset: number, limit: number, sort?: ListSort): Promise<EmailRow[]>;
  /** A page of All Inboxes over `accountIds` as conversations, in the order of `sort` as `listConversations` (newest first without it); a conversation never spans accounts. */
  listViewConversations(accountIds: number[], offset: number, limit: number, read?: ReadFilter, sort?: ListSort): Promise<EmailRow[]>;
  /** Brings the local store up to date with the server. Rejects with a
   * `BridgeError`, whose `kind` says what failed. The mail is always
   * synced; `all` (the default) also reads the identities, automatic
   * replies, rules, templates, quota, calendars and contacts, which a shell
   * may otherwise read on a schedule of its own (card p2-35, D79). */
  syncAccount(accountId: number, options?: { all?: boolean }): Promise<SyncReport>;
  /**
   * Whether opening the account should sync it (card p2-34): false while
   * its push stream is open or within a minute of a successful sync. A
   * shell without it (the web client) leaves the UI to its own record.
   */
  syncDue?(accountId: number): Promise<boolean>;
  /** A message for the reading pane; its body is fetched on first open. */
  /**
   * `showImages` is the reader's choice to load this message's remote images;
   * it counts only under the Ask policy (see `getPrivacy`), never in Junk.
   * Without it the policy, the trust list and the folder decide (D52).
   */
  loadMessage(emailId: number, showImages?: boolean): Promise<Message>;

  /** Addresses the account may send from, as of the last sync. */
  listIdentities(accountId: number): Promise<Identity[]>;
  /** A new, empty draft; it reaches the server on its first save. */
  createDraft(accountId: number): Promise<Draft>;
  /**
   * A new draft from the `mailto:` address of a clicked link (card ux-141):
   * its To, Cc, subject and text as the core reads them. From the account of
   * the message `emailId`, or `accountId` for an opened message file.
   */
  createAddressDraft(address: string, emailId: number | null, accountId: number | null): Promise<Draft>;
  /** A reply or forward of a stored message, with the original quoted. */
  createReply(emailId: number, mode: ReplyMode): Promise<Draft>;
  loadDraft(draftId: number): Promise<Draft>;
  /** Stores the fields and queues the draft for the server. */
  saveDraft(draftId: number, fields: DraftFields): Promise<void>;
  /**
   * Moves the draft to another account with these fields (card ux-10): a new
   * draft on that account replaces it, its save and the removal of the old
   * draft's server copies are queued. Returns the draft with its new id.
   */
  moveDraft(draftId: number, accountId: number, fields: DraftFields): Promise<Draft>;
  /**
   * Stores the final fields and queues the message for sending. With
   * `sendAt` (seconds since the epoch) it is not sent before then: send
   * later and undo send (card p4-13).
   */
  sendDraft(draftId: number, fields: DraftFields, sendAt?: number | null): Promise<void>;
  /**
   * Takes back a send that has not happened yet. "editable": the draft can
   * be edited now. "queued": the server holds the message and its
   * cancellation is queued; the draft becomes editable when that is done.
   */
  unscheduleDraft(draftId: number): Promise<"editable" | "queued">;
  /** The longest delay in seconds the account's server holds a message for sending later; null when it cannot (the send then waits in this app). */
  delayedSendLimit(accountId: number): Promise<number | null>;
  /**
   * The mailbox quota last read from the account's server (card p4-15): the usage when a limit is
   * set, `{ unlimited: true }` when the server offers quota but sets no limit, null when it does
   * not report quota or nothing was read yet (card p5-11).
   */
  accountQuota(accountId: number): Promise<Quota | QuotaUnlimited | null>;
  /**
   * What the reading pane does about a message's read-receipt request under
   * the user's policy (card p4-14). Called after the message was opened;
   * under "Never send" and "Always send" the answer is queued here.
   */
  receiptState(emailId: number, policy: ReceiptPolicy, outsideDomain: boolean): Promise<ReceiptAnswer>;
  /** The read-receipt bar: Send receipt (`send`) or Don't send. Never asked again either way. */
  answerReceipt(emailId: number, send: boolean): Promise<void>;
  /** What a received delivery or read report says; null for any other message. */
  reportSummary(emailId: number): Promise<ReportSummary | null>;
  /** The account's server returns delivery receipts, as the last sync found. */
  deliveryReceipts(accountId: number): Promise<boolean>;
  /** Adds the category `name` to a message (`on`) or removes it (card p4-23); queued. */
  setCategory(emailId: number, name: string, on: boolean): Promise<void>;
  /** Sets the follow-up of a message; the keyword changes are queued. */
  setFollowUp(emailId: number, target: FollowUpTarget, context: DateContext): Promise<void>;
  /** The account's master list of categories on this device. */
  getCategoryList(accountId: number): Promise<CategoryDef[]>;
  /** Replaces the master list; mail keeps its categories. */
  setCategoryList(accountId: number, list: CategoryDef[]): Promise<void>;
  /** Deletes the draft and queues the removal of its server copies. */
  discardDraft(draftId: number): Promise<void>;
  /** Makes a draft whose send failed editable again. */
  reopenDraft(draftId: number): Promise<void>;
  /** Retries a draft's failed operations now. */
  retryDraft(draftId: number): Promise<void>;
  /** The local draft a message in the Drafts folder belongs to, if any. */
  draftForEmail(emailId: number): Promise<number | null>;
  /** Drafts waiting for the server: queued sends and unsaved changes. */
  listOutbox(accountId: number): Promise<OutboxItem[]>;

  setRead(emailId: number, read: boolean): Promise<void>;
  setFlagged(emailId: number, flagged: boolean): Promise<void>;
  /**
   * Moves a message out of `fromMailboxId` into `toMailboxId`. Without
   * `fromMailboxId` (search results) it leaves every other folder.
   */
  moveEmail(emailId: number, fromMailboxId: number | null, toMailboxId: number): Promise<void>;
  /** Moves a message to Deleted Items. */
  deleteEmail(emailId: number): Promise<void>;
  /**
   * Conversation view: the same three actions on every message of the
   * conversation of `emailId` that is in `mailboxId`; the conversation's
   * messages in other folders stay where they are.
   */
  moveConversation(emailId: number, fromMailboxId: number, toMailboxId: number): Promise<void>;
  deleteConversation(emailId: number, mailboxId: number): Promise<void>;
  setConversationFlagged(emailId: number, mailboxId: number, flagged: boolean): Promise<void>;
  /** Deletes a message in Deleted Items permanently. Ask the user first. */
  destroyEmail(emailId: number): Promise<void>;
  /** Changes the server refused; their effect was undone. */
  listFailedChanges(accountId: number): Promise<FailedChange[]>;
  dismissChange(accountId: number, operationId: number): Promise<void>;
  /** Calendar and contacts changes the server refused and rolled back, newest first (card ux-87). */
  listRefusedPimChanges(accountId: number): Promise<RefusedPimChange[]>;
  /** Removes one refused calendar or contacts change, wherever it is shown. */
  dismissRefusedPimChange(accountId: number, id: number): Promise<void>;
  /**
   * Makes a refused change again, if its message and destination folder
   * still exist; otherwise rejects and the change stays listed.
   */
  retryChange(accountId: number, operationId: number): Promise<void>;
  /**
   * Stored messages of the account matching the text and the filters, newest
   * first. Without text the filters alone select the messages.
   */
  searchLocal(accountId: number, text: string, filters?: SearchFilters): Promise<EmailRow[]>;
  /**
   * The stored messages of several accounts or folders matching the text and
   * the filters (a target's folder replaces the Folder filter), merged newest
   * first, at most 200; each row carries its `accountId` (D68).
   */
  searchLocalIn(targets: SearchTarget[], text: string, filters?: SearchFilters): Promise<EmailRow[]>;
  /**
   * Asks the server for the text; the results are stored, and those that pass
   * the filters are returned.
   */
  searchServer(accountId: number, text: string, filters?: SearchFilters): Promise<EmailRow[]>;
  /**
   * Creates a folder under `parentId` (top level without one). The folder is
   * in the store at once and is created on the server through the queue; mail
   * can be moved into it meanwhile.
   */
  createMailbox(accountId: number, name: string, parentId: number | null): Promise<Mailbox>;
  /** Renames a folder through the queue (card p4-19). Folders with a role are refused. */
  renameMailbox(mailboxId: number, name: string): Promise<void>;
  /** Moves a folder under `parentId`, or to the top level with null. */
  moveMailbox(mailboxId: number, parentId: number | null): Promise<void>;
  /** What deleting the folder would do: move it into Deleted Items, or delete it for good. */
  folderDeletion(mailboxId: number): Promise<FolderDeletion>;
  /** Deletes a folder (into Deleted Items, or for good when it is already there). Ask the user first. */
  deleteMailbox(mailboxId: number): Promise<FolderDeletion>;
  /** Marks every message of the folder read, on the server too. */
  markMailboxRead(mailboxId: number): Promise<void>;
  /** Deletes every message of Deleted Items or Junk for good, with its subfolders. Ask the user first. */
  emptyMailbox(mailboxId: number): Promise<void>;
  /**
   * Junk (`junk` true: to the Junk folder with `$junk`) or Not junk (to the
   * Inbox with `$notjunk`) for a message shown in `fromMailboxId`.
   */
  markJunk(emailId: number, fromMailboxId: number | null, junk: boolean): Promise<void>;
  /**
   * Unsubscribes from the list of a message (card ux-59) after the reader
   * confirmed `kind` going to `domain`; the shell reads the target from the
   * stored message again and refuses if it now offers anything else.
   * Absent where a shell offers none.
   */
  unsubscribe?(emailId: number, kind: UnsubscribeKind, domain: string): Promise<void>;
  /** Adds a sender to the blocked senders (saved in the account's rules); see `Rules.blocked`. */
  blockSender(accountId: number, address: string): Promise<void>;
  unblockSender(accountId: number, address: string): Promise<void>;
  /** Fetches the next older messages of a folder into the store. */
  loadOlder(mailboxId: number): Promise<OlderReport>;
  /**
   * The folder the list shows, or null; the background download of message
   * lists takes it first (D49). `atEnd` when the user scrolled to the end of
   * it while it is incomplete: its download then goes on even while Low
   * Power Mode or a metered network pauses the background (card ux-35).
   * Never reaches the server itself.
   */
  focusMailbox(mailboxId: number | null, atEnd?: boolean): Promise<void>;
  /** Calls `handler` after each page of the background download of message lists (D49). */
  onMailCoverage(handler: (event: MailCoverage) => void): Promise<() => void>;
  /**
   * The account's offline mail: the body window and storage limit, what is
   * downloaded and how the background work stands (card ux-36, D49). Null
   * where the client has none (the web client). `bodyBytes` and `searchBytes`
   * are 0 unless `detail` is set: they are sums over whole tables, so only
   * Settings asks for them.
   */
  offlineMail(accountId: number, detail?: boolean): Promise<OfflineMail | null>;
  /**
   * Sets the months of mail whose contents are downloaded ahead (0 for all)
   * and the storage limit in MiB (null for no limit). A shorter window
   * deletes nothing at once; a smaller limit evicts at once (card ux-36).
   */
  setBodyPolicy(accountId: number, windowMonths: number, cacheMb: number | null): Promise<void>;
  /**
   * Sets how fast the account's background work downloads (card perf-07,
   * D109); applies from the next background step.
   */
  setDownloadSpeed(accountId: number, speed: DownloadSpeed): Promise<void>;
  /**
   * The account's automatic replies as the store holds them. `supported` is
   * false for accounts whose server offers none; the UI then shows nothing.
   */
  getAutoReplies(accountId: number): Promise<AutoReplies>;
  /** Stores the settings and queues them for the server; returns at once. */
  setAutoReplies(accountId: number, fields: AutoReplyFields): Promise<void>;
  /** Removes the note about a refused save. */
  dismissAutoRepliesFailure(accountId: number): Promise<void>;
  /** Which signature saves wait for the server, and why one was refused. */
  getSignatureState(accountId: number): Promise<SignatureState>;
  /**
   * Stores an identity's signature (the core sanitizes the HTML) and queues
   * it for the server; returns at once.
   */
  setSignature(accountId: number, identityId: number, html: string, reply?: ReplySignature): Promise<void>;
  /** Removes the note about a refused signature save. */
  dismissSignatureFailure(accountId: number): Promise<void>;
  /**
   * The account's templates and quick text as the store holds them, with the
   * saves still waiting for the server and the reason the last one was
   * refused (card ux-57, D62).
   */
  getTemplates(accountId: number): Promise<TemplatesState>;
  /**
   * Creates a template or quick text, or with `templateId` replaces it, and
   * queues it for the server; returns its id at once. The core sanitizes the
   * HTML and rejects input with a sentence for the user.
   */
  saveTemplate(accountId: number, templateId: number | null, input: TemplateInput): Promise<number>;
  /** Removes one and queues the removal of its server copy. */
  deleteTemplate(templateId: number): Promise<void>;
  /** Removes the note about a refused template save. */
  dismissTemplateFailure(accountId: number): Promise<void>;
  /** Saves one as an `.eml` file; resolves with the file name, or null if the user cancelled. */
  exportTemplate(templateId: number): Promise<string | null>;
  /** Makes templates from message files the user picks; null if the user cancelled. */
  importTemplates(accountId: number): Promise<ImportedTemplates | null>;
  /**
   * The account's rules as the store holds them: the rows of the server's
   * active Sieve script, whichever program wrote it (D72). `supported` is
   * false for accounts whose server stores no Sieve scripts; the UI then
   * shows nothing.
   */
  getRules(accountId: number): Promise<Rules>;
  /**
   * Saves the rows the dialog edited on `base` while the server was
   * expected to hold `expected` (both from `Rules`, or from a conflict after
   * "Apply my changes again"), and queues the script for the server. Answers
   * at once; `conflict` is null when the save was queued, else the script
   * changed meanwhile and nothing was saved. `replaceReserved` is the
   * user's agreement to replace the server's active automatic-reply script.
   */
  setRules(
    accountId: number,
    base: string,
    expected: string | null,
    rows: RuleEdit[],
    replaceReserved: boolean,
  ): Promise<{ conflict: RulesConflict | null }>;
  /** Removes the note about a refused save. */
  dismissRulesFailure(accountId: number): Promise<void>;
  /**
   * How many stored messages of a folder the rule matches; reads only the
   * store. Fails for a rule that looks at Cc, which the store does not keep.
   */
  countRuleMatches(mailboxId: number, rule: Rule): Promise<RuleRun>;
  /**
   * Runs the rule on the stored messages of a folder; the moves and flags are
   * queued like changes made by hand, so they also work offline.
   */
  runRuleNow(mailboxId: number, rule: Rule): Promise<RuleRun>;
  /**
   * Run rules now for an account whose rules run on this computer on arrival (card p5-14): the rules of
   * `blocks` (rows' blocks) on the stored mail of the folder at `folder` (a path of `Rules.folders`), and
   * its subfolders with `subfolders`. Without `run` it only counts; with it the changes are queued.
   */
  runLocalRules(
    accountId: number,
    blocks: number[],
    folder: string,
    subfolders: boolean,
    run: boolean,
  ): Promise<LocalRulesRun>;
  /** Deletes the rules kept on this computer after the server began to keep rules (card p5-14, D82). */
  deleteKeptRules(accountId: number): Promise<void>;
  /**
   * Calls `handler` when rules that run on this computer moved mail that arrived while NoMailer was
   * closed (card p5-14). Never fires in the web client.
   */
  onRulesSorted(handler: (sorted: RulesSorted) => void): Promise<() => void>;
  /** Calls `handler` as the changes of Run rules now are sent (card p5-14). Never fires in the web client. */
  onRulesProgress(handler: (progress: RulesProgress) => void): Promise<() => void>;
  /**
   * Calls `handler` with the account id whenever the shell synced an
   * account by itself (push or the periodic fallback), so the UI can read
   * the store again. Resolves to a function that stops the calls.
   */
  onMailChanged(handler: (accountId: number) => void): Promise<() => void>;
  /**
   * Calls `handler` when the shell synced only the calendars, the contacts
   * or both of an account because push reported changes to them (card
   * p4-10). A sync that covered mail is announced by `onMailChanged`
   * instead, which covers calendars and contacts too. Never fires in the
   * web client, whose syncs always cover mail, calendars and contacts.
   */
  onPimChanged(handler: (event: PimChangedEvent) => void): Promise<() => void>;
  /**
   * Calls `handler` with a shortcut action (`reply`, `delete`, …) when the
   * user picks a mail command from the macOS menu bar (ux-06). Never fires
   * where there is no menu bar (other platforms, the web client).
   */
  onMenuCommand(handler: (action: string) => void): Promise<() => void>;
  /** Tells the menu bar which mail commands apply now; the rest are disabled. A no-op without a menu bar. */
  setMenuState(enabled: string[]): Promise<void>;
  /**
   * Tells the tray (card ux-107) what only the window knows: whether the app
   * is offline and whether the system writes times on a 12-hour clock.
   * Desktop only.
   */
  setTrayStatus?(offline: boolean, hour12: boolean): Promise<void>;
  /**
   * A command picked in the tray menu (card ux-107): Show all, New message,
   * New event or Sync now. Desktop only; the shell has already brought the
   * main window forward.
   */
  onTrayCommand?(handler: (action: TrayCommand) => void): Promise<() => void>;
  /**
   * Tells the shell that the main window has drawn its first view, in the
   * dark or light theme, so a window built hidden is shown (start-up). A
   * no-op where the page is already shown (the web client).
   */
  windowReady(dark: boolean): Promise<void>;
  /**
   * Calls `handler` after a sync the shell started by itself (push or the
   * periodic fallback, on the desktop and on the web) failed, or succeeded
   * again after a failure (`error` is null then), and when push stops
   * because the server refused the sign-in. Resolves to a function that
   * stops the calls.
   */
  onSyncError(handler: (event: SyncErrorEvent) => void): Promise<() => void>;
  /**
   * Saves an attachment where the user chooses in a native dialog, or with
   * `open` opens it with the system's application. Resolves to the file
   * name, or null if the user cancelled. Programs and scripts are never
   * opened, only saved.
   */
  saveAttachment(emailId: number, index: number, open: boolean): Promise<string | null>;
  /**
   * Saves the attachments `indexes` of a stored message into one folder (card
   * ux-26): the desktop asks for the folder, numbers names that are taken and
   * never overwrites; the web client downloads each file. Resolves to `null`
   * when the user cancelled the folder dialog.
   */
  saveAllAttachments(emailId: number, indexes: number[]): Promise<SaveAllResult | null>;
  /** The decoded bytes of an attachment of a stored message, for the preview (card p4-22). */
  attachmentData(emailId: number, index: number): Promise<Uint8Array>;
  /** The bytes of an event attachment, for the preview (card p4-22); downloaded when not stored. */
  eventAttachmentData(eventId: number, key: string): Promise<Uint8Array>;
  /**
   * Saves an event attachment where the user chooses, or opens it (desktop);
   * the web client downloads it. Resolves to the file name, or null if cancelled.
   */
  saveEventAttachment(eventId: number, key: string, name: string, open: boolean): Promise<string | null>;
  /** Whether the shell shows Word, Excel and PowerPoint files in a window of their own (card ux-142; desktop only). */
  readonly showsOfficeFiles: boolean;
  /**
   * Opens an attached Word, Excel or PowerPoint file in a window that shows
   * it, or brings that window to the front. `name` is the name on its chip.
   */
  openOfficeFile(file: OfficeFile, name: string): Promise<void>;
  /** Saves or opens a file attached to a draft; see `saveAttachment` (Office files, card ux-142). */
  saveDraftAttachment(draftId: number, attachmentId: number, open: boolean): Promise<string | null>;
  /** Mutes or unmutes the conversation of an email (`$muted`, card p4-22). */
  muteConversation(emailId: number, muted: boolean): Promise<void>;
  /**
   * Snoozes an email until `until` (seconds since the Unix epoch) out of the
   * folder `mailboxId` (null from search or a unified view): the time is kept
   * as a keyword and the email moves to the Snoozed folder (card ux-56, D61).
   * With `conversation`, every message of its conversation in that folder.
   */
  snoozeEmail(emailId: number, mailboxId: number | null, until: number, conversation: boolean): Promise<void>;
  /** Brings a snoozed email back to the Inbox now, as it is (card ux-56). */
  unsnoozeEmail(emailId: number): Promise<void>;
  /**
   * Wakes snoozed mail whose time has come; resolves to how many came back.
   * The desktop shell does this itself and resolves to 0 (card ux-56).
   */
  wakeSnoozed(): Promise<number>;
  /** True when the shell wakes snoozed mail by itself, so the window needs no timer for it (card perf-09). */
  readonly shellWakesSnoozed?: boolean;
  /** Pins or unpins an email, or its conversation in `mailboxId` (`pin:top`, card ux-56). */
  pinEmail(emailId: number, mailboxId: number | null, pinned: boolean, conversation: boolean): Promise<void>;
  /**
   * The contact photos of these addresses as `data:` URIs, keyed by the
   * address in lower case; addresses without a photo are left out (card p4-22).
   */
  contactPhotos(addresses: string[]): Promise<Record<string, string>>;

  /** The files attached to a draft. */
  listDraftAttachments(draftId: number): Promise<DraftAttachment[]>;
  /** The bytes of one file attached to a draft, for the composer's preview and to place a picture in the body (card ux-96). */
  draftAttachmentData(draftId: number, attachmentId: number): Promise<Uint8Array>;
  /**
   * Lets the user pick files in a native dialog and attaches them to the
   * draft. Resolves to the draft's attachments; a cancelled dialog changes
   * nothing. Rejects when a file is too large for the account's server (its stated limit, else 25 MB per message).
   */
  attachFiles(draftId: number): Promise<DraftAttachment[]>;
  /** Removes a file from the draft; resolves to the remaining attachments. */
  removeAttachment(draftId: number, attachmentId: number): Promise<DraftAttachment[]>;
  /**
   * Attaches an image that was pasted or inserted in the composer, through
   * the same draft-attachment path as a picked file. `name` carries the image
   * type in its extension (png, jpg, jpeg, gif, webp). Resolves to the
   * draft's attachments.
   */
  attachImage(draftId: number, name: string, data: Uint8Array): Promise<DraftAttachment[]>;
  /**
   * Attaches a file of any type that the page holds as bytes (a file pasted
   * from the Finder or dropped in a browser, card ux-92), through the same
   * draft-attachment path. Resolves to the draft's attachments; rejects with
   * the limit message when it does not fit.
   */
  attachFileData(draftId: number, name: string, data: Uint8Array): Promise<DraftAttachment[]>;
  /**
   * Calls `handler` while files other than pictures are dragged over the
   * window and when they are dropped (card ux-92). Only the desktop shell
   * needs it, for the reason given at `onPictureDrop`: the shell attaches each
   * dropped file to the draft `draftId()` names itself, reading only paths of
   * the window's own drop, and the page receives the draft's attachments, never
   * a path. The web client delivers those drops to the page and never calls it.
   */
  onAttachmentDrop(handler: (event: AttachmentDropEvent) => void, draftId: () => number): Promise<() => void>;
  // ---- files in and out (card p4-20) -------------------------------------------

  /**
   * Opens the system's print dialog for this window (a browser's print
   * dialog on the web). The UI puts its print-only document in the page
   * first.
   */
  printPage(): Promise<void>;
  /**
   * Saves a stored message as an `.eml` file where the user chooses (a
   * download on the web). Resolves to the file name, or null when the user
   * cancelled.
   */
  saveEml(emailId: number): Promise<string | null>;
  /** Whether the shell can start a native drag of files out of the window (desktop only). */
  readonly canDragOut: boolean;
  /**
   * The shell does not download message lists in the background (D49, slice
   * 5, the web client): `loadOlder` lists one more page of the open folder,
   * which the list asks for as it is scrolled, and the progress row shows
   * only while that page is on its way.
   */
  readonly backfillOnScroll: boolean;
  /** Starts dragging stored messages out of the window as `.eml` files. */
  dragMessages(emailIds: number[]): Promise<void>;
  /** Starts dragging one attachment of a stored message out of the window as a file. */
  dragAttachment(emailId: number, index: number): Promise<void>;
  /** Lets the user pick a message file (`.eml`) and opens it; null when the user cancels. */
  openEmlFile(): Promise<EmlFile | null>;
  /**
   * Calls `handler` while a file is dragged over the window and when message
   * files are dropped on it (opened, or the reason one was not).
   */
  onFileDrop(handler: (event: FileDropEvent) => void): Promise<() => void>;
  /**
   * Calls `handler` while picture files are dragged over the window and when
   * they are dropped, with the pointer position in the window's CSS pixels.
   * Only the desktop shell needs it: its drag-and-drop handler takes every
   * drag that enters the window, so the page sees no HTML5 `drop` for a file
   * (card ux-30). The web client delivers those drops to the page itself and
   * never calls the handler. A dropped file that is named like a picture but
   * cannot be read as one is attached to the draft `draftId()` names instead
   * (card ux-135), reported like the files of `onAttachmentDrop`.
   */
  onPictureDrop(handler: (event: PictureDropEvent) => void, draftId: () => number): Promise<() => void>;
  /** The opened message again, with its remote images shown when `showImages`. */
  renderEml(token: string, showImages: boolean): Promise<Message>;
  /** Saves or opens an attachment of an opened message file; see `saveAttachment`. */
  saveEmlAttachment(token: string, index: number, open: boolean): Promise<string | null>;
  /** Saves a copy of the opened message file where the user chooses. */
  saveEmlCopy(token: string): Promise<string | null>;
  /** Forgets an opened message file. */
  closeEml(token: string): Promise<void>;
  /**
   * Imports an opened message file into a folder of an account with the
   * server's import. Rejects with the reason when the account's server
   * cannot import a file.
   */
  importEml(token: string, mailboxId: number): Promise<EmlImportResult>;
  /**
   * Uploads a folder on this computer into a server folder of the same
   * account with the import job (card ux-41, D51, slice 5); resolves to
   * the job's id, whose progress arrives as an import's. Local copies are
   * deleted once the server confirmed them, unless `keepCopy`.
   */
  uploadLocalFolder(accountId: number, folderId: number, targetId: number, keepCopy: boolean): Promise<number>;
  /** Uploads chosen local messages, for example dragged onto a server folder. */
  uploadLocalEmails(accountId: number, emailIds: number[], targetId: number, keepCopy: boolean): Promise<number>;
  /**
   * Copies a folder (with its subfolders when asked) into another of the
   * user's own accounts, under `targetParentId` or at its top level when
   * null, with the import job (card ux-61, D66); resolves to the job's id,
   * whose progress arrives as an import's. The source is not changed.
   */
  copyFolderToAccount(
    folderId: number,
    includeSubfolders: boolean,
    targetAccountId: number,
    targetParentId: number | null,
  ): Promise<number>;
  /** Deletes the local copies of messages the server also holds; resolves to how many went. */
  removeLocalDuplicates(accountId: number): Promise<number>;
  /**
   * Saves the contact cards of an address book (all of the account's when
   * `addressBookId` is null), or only `contactIds`, as a `.vcf` file. Null
   * when the user cancelled.
   */
  exportContacts(
    accountId: number,
    addressBookId: number | null,
    contactIds: number[] | null,
  ): Promise<ExportedFile | null>;
  /** Saves the events of a calendar (all of the account's when null) as an `.ics` file. */
  exportCalendar(accountId: number, calendarId: number | null): Promise<ExportedFile | null>;
  /**
   * Exports a mail folder as an `.mbox` file. Asks where to save, then runs
   * in the background: progress and the end come to `onExportProgress`.
   * Resolves to the file name, or null when the user cancelled.
   */
  exportMailbox(mailboxId: number): Promise<string | null>;
  /** Stops the running mail export; the partial file is removed. */
  cancelExport(): Promise<void>;
  /** Calls `handler` with the progress and the end of a mail export. */
  onExportProgress(handler: (progress: ExportProgress) => void): Promise<() => void>;
  /** Whether the shell can open a message in a window of its own. */
  readonly hasMessageWindow: boolean;
  /** Opens a stored message in a window of its own, or brings its window forward. */
  openMessageWindow(emailId: number): Promise<void>;
  /** Closes the message window this is called from. */
  closeMessageWindow(): Promise<void>;
  /** Whether the shell can open the composer in a window of its own. */
  readonly hasComposerWindow: boolean;
  /**
   * A click on an email address in a message frame is a navigation the shell
   * decides, so the frame's sandbox must let it start (card ux-141, D119):
   * the desktop app on macOS. Elsewhere the page takes the click itself.
   */
  readonly framesOpenMailAddresses: boolean;
  /**
   * Opens the draft in a composer window, or brings its window forward. The
   * caller saves the draft first and stops editing it. `open: "template"`
   * opens the Insert template picker with the new window (card ux-120).
   */
  openComposer(draftId: number, open?: ComposerOpen): Promise<void>;
  /** Closes the composer window this is called from, after the draft was saved, sent or discarded. */
  closeComposer(): Promise<void>;
  /** Calls `handler` when the user asks to close this composer window (the draft is then saved and the window closed). */
  onComposerCloseRequested(handler: () => void): Promise<() => void>;
  /** Calls `handler` when a composer window closed, so the lists can refresh. */
  onComposerClosed(handler: () => void): Promise<() => void>;
  /** Lets the user pick a PST file; `null` when the user cancels. */
  importPickPst(): Promise<PstPreview | null>;
  /** Starts importing the chosen folders into a new top-level folder. */
  importStart(
    token: string,
    accountId: number,
    folders: string[],
    target: string,
    calendarTarget?: string,
    contactsTarget?: string,
  ): Promise<number>;
  importJobs(): Promise<ImportJob[]>;
  /** Stops the running job after its current batch. */
  importStop(jobId: number): Promise<void>;
  importResume(jobId: number): Promise<void>;
  /** Forgets a job; mail already imported stays on the server. */
  importDiscard(jobId: number): Promise<void>;
  importReport(jobId: number): Promise<ImportReport>;
  onImportProgress(handler: (progress: ImportProgress) => void): Promise<() => void>;
  /** Lets the user pick a `.ics` file (`calendar`) or a `.vcf` or CSV file (`contacts`); `null` when cancelled. */
  importPimPick(kind: "calendar" | "contacts"): Promise<PimFile | null>;
  /** What the picked file holds; for CSV, `mapping` and `encoding` override the suggestions. */
  importPimPreview(
    token: string,
    encoding?: string | null,
    mapping?: CsvMapping[] | null,
  ): Promise<PimPreview>;
  /** Imports the file into an existing calendar or address book, or a new one with `newName`. */
  importPimRun(
    token: string,
    accountId: number,
    collectionId: number | null,
    newName: string | null,
    encoding?: string | null,
    mapping?: CsvMapping[] | null,
  ): Promise<PimRunResult>;
  /** How this shell shows Settings and which parts it can back (card p4-08). */
  settings: SettingsShell;
  /**
   * Opens Settings at a page, or brings them to the front. On the desktop
   * Settings are a window of their own (D28). Where `settings.window` is
   * false the main view shows them in a dialog; this then only tells an open
   * dialog to show the page.
   */
  openSettings(page?: SettingsPage): Promise<void>;
  /** Calls the handler when an open Settings view is asked to show a page. */
  onSettingsPage(handler: (page: SettingsPage) => void): Promise<() => void>;
  /** Tells every window that something it shows has changed. */
  settingsChanged(topic: SettingsTopic): Promise<void>;
  /** Calls the handler when a window reports a change; see `settingsChanged`. */
  onSettingsChanged(handler: (topic: SettingsTopic) => void): Promise<() => void>;
  /** Opens the third-party licence notices shipped with the app. */
  openLicences(): Promise<void>;
  /**
   * Opens a help page in the system browser, never in the app (card p5-12):
   * a sign-in profile's `helpUrl` or a link in a server's text. Only
   * `https:` addresses; others are refused.
   */
  openLink(url: string): Promise<void>;
  /**
   * Opens a link of a message after the user confirmed the warning of a
   * suspicious link (card ux-101): any `http:` or `https:` address.
   */
  openMailLink(url: string): Promise<void>;
  /**
   * A link of a message was clicked and cancelled in its frame (card ux-102)
   * or in a text message (card ux-140): the address as the document has it,
   * for the shell to decide as it decides a navigation (open outside, warn or
   * nothing).
   */
  followFrameLink?(href: string): Promise<void>;
  /**
   * A suspicious link was clicked in a message of this window (card
   * ux-101): the handler gets the link's id, from the `href` of its
   * stand-in address. The web client's frames have no navigation policy, so
   * there it is called only for clicks given to `followFrameLink`.
   */
  onMailLink?(handler: (id: string) => void): Promise<() => void>;
  /**
   * An email address was clicked in a message of this window (card ux-141):
   * the handler gets the `mailto:` address and opens New message.
   */
  onMailAddress?(handler: (address: string) => void): Promise<() => void>;
  /** Hands a `mailto:` address to the system's mail program (card ux-141). */
  openMailAddress(address: string): Promise<void>;
  /**
   * Writes one line about an uncaught error of this window to the shell's
   * log, from where it reaches the problem report (card p2-41). The shell
   * redacts and cuts it. Never rejects the caller's work: errors are the
   * caller's to swallow.
   */
  logUiError(line: string): Promise<void>;
  /** Opens the developer tools of the calling window; refused outside debug builds of the desktop shell. */
  openDevtools(): Promise<void>;
  /**
   * Opens the system's emoji and symbol picker for the focused field (card
   * ux-94, D93): the Character Viewer on macOS. Resolves to false where the
   * shell has no way to open one (the web client, Windows and Linux).
   */
  showCharacterPalette(): Promise<boolean>;
  /** Version, update channel and whether this build can update itself (P2). */
  getUpdateState(): Promise<UpdateState>;
  setUpdateChannel(channel: UpdateChannel): Promise<void>;
  /** Asks the update server of the chosen channel; `null` means up to date. */
  checkForUpdate(): Promise<UpdateOffer | null>;
  /** Installs the update found by the last check and restarts the app. */
  installUpdate(): Promise<void>;
  /** Calls the handler with the download progress while an update installs. */
  onUpdateProgress(handler: (progress: UpdateProgress) => void): Promise<() => void>;
  /** Calendars and events (P3). */
  calendar: CalendarBridge;
  /** Browser sign-in with OAuth (D17); null where the shell has none (the desktop app). */
  oauth: OAuthBridge | null;

  /** Who a folder is shared with, from the local store (cards p4-16, p4-17). */
  folderShares(mailboxId: number): Promise<ShareRow[]>;
  /** Who a calendar or address book is shared with, from the local store. */
  collectionShares(collectionId: number): Promise<ShareRow[]>;
  /** Shares a folder at a preset, or stops sharing it with `preset` null; queued. */
  shareFolder(mailboxId: number, principalId: string, preset: SharePreset | null): Promise<void>;
  /** Shares a calendar or address book at a preset, or stops with null; queued. */
  shareCollection(collectionId: number, principalId: string, preset: SharePreset | null): Promise<void>;
  /** Searches the server's directory for people to share with (needs the network). */
  searchPrincipals(accountId: number, text: string): Promise<Principal[]>;
  /** What others share with the user through this account. */
  sharedWithMe(accountId: number): Promise<LinkedSummary[]>;
  /** The organization's directory from the store; works offline (card p4-21). */
  directoryList(accountId: number): Promise<Directory>;
  /** Reads the directory from the server now, then returns it (needs the network). */
  refreshDirectory(accountId: number): Promise<Directory>;
  /** The account list changed (linked accounts added or removed); desktop only. */
  onAccountsChanged?(handler: () => void): Promise<() => void>;
  /**
   * The operation queue changed: a change was queued, or a run of the queue
   * finished (card p2-37). The outbox, failed changes and pending settings
   * are read again on it instead of every few seconds; desktop only.
   */
  onQueueChanged?(handler: () => void): Promise<() => void>;
  /**
   * A new-mail notification was clicked (card ux-49): open this folder and,
   * when given, this message. Desktop only; the shell has already brought the
   * main window forward.
   */
  onOpenMessage?(handler: (target: OpenTarget) => void): Promise<() => void>;

  /**
   * Address books of an account with their contact groups. Empty when the
   * account's server offers no contacts (and always in the web client).
   */
  listAddressBooks(accountId: number): Promise<AddressBook[]>;
  /** Individual contacts of an address book by name; `query` words must all occur. */
  listContacts(accountId: number, bookId: number, query: string): Promise<ContactRow[]>;
  getContact(contactId: number): Promise<Contact>;
  /**
   * The newest messages to or from the card's addresses, from the local
   * store (From and To fields; not Cc). Empty for a group.
   */
  contactRecentMail(contactId: number, limit: number): Promise<EmailRow[]>;
  /**
   * The next occurrence of each event that has one of the card's addresses
   * as organizer or participant, nearest first, from the local store.
   */
  contactUpcomingEvents(contactId: number, zone: string, limit: number): Promise<EventHit[]>;
  /** The contact with this address in the account's address books, if any. */
  findContact(accountId: number, email: string): Promise<Contact | null>;
  /** Writes go through the operation queue; the id is local. */
  createContact(accountId: number, bookId: number, input: ContactInput): Promise<number>;
  updateContact(contactId: number, input: ContactInput): Promise<void>;
  /** Deletes a contact or a group; the members of a group stay contacts. */
  deleteContact(contactId: number): Promise<void>;
  createGroup(accountId: number, bookId: number, name: string): Promise<number>;
  renameGroup(groupId: number, name: string): Promise<void>;
  /** Sets the group's members to exactly these contacts. */
  setGroupMembers(groupId: number, memberIds: number[]): Promise<void>;
  /**
   * Recipient autocomplete from the local store: contacts, groups and recent
   * senders. The web client offers recent senders only.
   */
  suggestRecipients(accountId: number, query: string): Promise<Suggestion[]>;
  /**
   * Stops suggesting a Recent address until mail naming it arrives again
   * (card ux-95, D90). Kept on this device; nothing is sent to a server.
   */
  dismissSuggestion(accountId: number, email: string): Promise<void>;
  /**
   * Events and contacts that match every word of `query`, for the shared
   * search. Reads the local store only; `zone` is the viewer's IANA zone.
   */
  searchPim(accountId: number, query: string, zone: string): Promise<PimSearchResults>;
}

export interface OAuthBridge {
  /** Sends the browser to the server's sign-in page; the page is left. */
  signIn(): Promise<void>;
  /**
   * Finishes a sign-in when the page was opened by the server's answer and
   * returns the account that was added, or null when it was not.
   */
  resume(): Promise<Account | null>;
  /** Whether an account of this tab was added through the sign-in (so Sign out or Sign in again applies). */
  hasAccount(): boolean;
  /** Whether the page holds sign-in tokens now; false after a sign-out or a refused renewal. */
  signedIn(): boolean;
  /**
   * Signs out: asks the server to revoke the refresh token, drops the tokens,
   * and removes the accounts that were added through the sign-in together with
   * the mail, calendar and contacts held for them in this tab.
   */
  signOut(): Promise<void>;
}

/** An event found by the shared search, with the occurrence to show for it. */
export interface EventHit {
  eventId: number;
  /** Null for an event that does not repeat. */
  recurrenceId: string | null;
  /** Milliseconds since the Unix epoch. */
  start: number;
  end: number;
  allDay: boolean;
  title: string;
  location: string | null;
  calendarIds: number[];
  /** No occurrence in the year before or the two years after now; `start` is not meaningful. */
  outsideWindow: boolean;
}

/** A contact found by the shared search. */
export interface ContactHit {
  id: number;
  name: string;
  /** The first address, or the organization. */
  subtitle: string;
}

export interface PimSearchResults {
  events: EventHit[];
  /** How many events matched; `events` holds the first few. */
  eventTotal: number;
  contacts: ContactHit[];
  contactTotal: number;
}

/** Single controls of the Settings pages that a shell may not back. */
export type SettingsControl = "rename-account" | "default-account" | "updates" | "licences" | "account-settings";

export interface SettingsShell {
  /** Settings are a window of their own; otherwise a dialog in the page. */
  window: boolean;
  /** Pages left out of the navigation and the settings search. */
  hiddenPages: readonly (SettingsPage | "general")[];
  /** Controls left out of their pages. */
  hidden: readonly SettingsControl[];
  /** Where passwords are kept, for the Accounts page. */
  passwordsKept: "keychain" | "memory";
}

/** Pages of Settings that can be opened directly. */
export type SettingsPage =
  | "accounts"
  | "appearance"
  | "shortcuts"
  /** Mail, Compose: the default font of new messages, replies and forwards (card ux-93). */
  | "compose"
  | "signatures"
  | "templates"
  | "auto-replies"
  | "rules"
  | "categories"
  | "calendar"
  | "contacts"
  | "notifications"
  | "privacy"
  | "import"
  | "diagnostics"
  /** Diagnostics with the Support contact field focused (card ux-127). */
  | "support"
  | "about"
  /** Advanced, Moving from Outlook (card ux-27). */
  | "outlook"
  /** Accounts, with the password field of the account with this id open (ux-05). */
  | `password-${number}`
  /** Accounts, with "Change account settings" of the account with this id open (ux-41). */
  | `server-${number}`
  /** Accounts, with the details of the account with this id open on General (ux-71). */
  | `details-${number}`
  /** Rules or Automatic replies of the account with this id: the selected folder's (D50). */
  | `rules-${number}`
  | `auto-replies-${number}`;

/**
 * What changed: the list of accounts, an appearance preference, an account's
 * mail settings (signatures, automatic replies, rules) or notifications.
 */
export type SettingsTopic = "accounts" | "appearance" | "mail" | "notifications" | "privacy" | "calendar" | "contacts";

/** Which stream of releases the app follows. */
export type UpdateChannel = "stable" | "beta";

export interface UpdateState {
  /** Version of this build. */
  version: string;
  channel: UpdateChannel;
  /** The channels this build can follow; a choice is offered only when there are several. */
  channels: UpdateChannel[];
  /** False when this build has no update address or key (and always on the web). */
  configured: boolean;
}

export interface UpdateOffer {
  version: string;
  notes: string | null;
  /** Release date, RFC 3339. */
  date: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/** What the reading pane does with remote images. `ask` is the default (D52); `block` is "Never load". */
export type RemoteImagesPolicy = "block" | "ask" | "always";

export interface Privacy {
  remoteImages: RemoteImagesPolicy;
  allowedSenders: string[];
  allowedDomains: string[];
}

/** What was decided for a message's remote images. */
export type ImagesState = "allowed" | "blocked" | "junk";

export interface NotifyFolder {
  id: number;
  name: string;
  role: MailboxRole | null;
  notify: boolean;
}

/** A tray menu command for the main window (card ux-107). */
/** What a composer opens with: the Insert template picker (card ux-120), or the fields of a clicked email address (card ux-141). */
export type ComposerOpen = "template" | "address";

export type TrayCommand = "allInboxes" | "newMessage" | "newEvent" | "sync" | "reportProblem";

/** A problem the app shows, as chosen in About of Report a problem (card ux-127). */
export interface ProblemChoice {
  /** The words shown, for example "Personal can’t sign in". */
  label: string;
  kind: "signIn" | "notSent" | "serverError";
  /** The account it is about; the report numbers it, never names it. */
  accountId: number | null;
}

/** What Report a problem sends (card ux-127). */
export interface ProblemReportMessage {
  accountId: number;
  /** null: Something else. */
  about: ProblemChoice | null;
  description: string;
  /** The report the user previewed, or null when not included. */
  report: string | null;
}

/** The tray icon's settings (card ux-107, D102). */
export interface TraySettings {
  /** "Show NoMailer in the menu bar": the icon, and the app keeps running when the window closes. */
  shown: boolean;
  /** "Show senders, subjects and meeting titles" in its menu. */
  details: boolean;
  /** Where the platform puts the icon, for the wording of Settings. */
  place: "menuBar" | "notificationArea" | "systemTray";
}

export interface NotifySettings {
  dockBadge: boolean;
  accounts: { accountId: number; folders: NotifyFolder[] }[];
}

export interface DraftAttachment {
  id: number;
  name: string;
  contentType: string;
  size: number;
}

/** What "Save all" did (card ux-26). */
export interface SaveAllResult {
  /** The folder's name (never its path); `null` on the web, where files are downloaded. */
  folder: string | null;
  saved: number;
  failed: { name: string; reason: string }[];
}

export interface Attachment {
  /** Position among the message's attachments. */
  index: number;
  name: string;
  contentType: string;
  /** Decoded size in bytes. */
  size: number;
  /** Marked inline or carrying a Content-ID. */
  inline: boolean;
  /** Shown in the body as a picture (`cid:`, card p4-18); the reader lists it only when asked. */
  shownInBody: boolean;
}

export interface FailedChange {
  operationId: number;
  /** What the user did, for example "Move". */
  action: string;
  subject: string | null;
  error: string | null;
  errorKind: ErrorKind | null;
}

/**
 * A calendar or contacts change the server refused; its effect is undone
 * (card ux-87, "Refused calendar and contacts changes" in
 * docs/02-architecture.md). The UI words `action` and `reason`.
 */
export interface RefusedPimChange {
  id: number;
  accountId: number;
  /** When it was refused, in milliseconds since the Unix epoch. */
  at: number;
  item: "event" | "contact" | "group" | "calendar" | "addressBook";
  action: "accept" | "tentative" | "decline" | "create" | "save" | "move" | "delete" | "colour" | "share";
  objectId: number | null;
  collectionId: number | null;
  /** The event's or card's `uid`; an invitation finds the answer to it. */
  uid: string | null;
  title: string;
  /** An event's local start, `YYYY-MM-DDTHH:MM:SS` or a date. */
  start: string | null;
  /** The meeting's organizer, by name or address. */
  organizer: string | null;
  reason: "permission" | "changed" | "gone" | "full" | "other";
  /** The item is still on the server: offer Open. */
  open: boolean;
}

/** What kind of failure an error is (card ux-05). */
export type ErrorKind = "auth" | "network" | "server" | "other";

/** What a sync of only calendars or contacts brought up to date. */
export interface PimChangedEvent {
  accountId: number;
  calendar: boolean;
  contacts: boolean;
}

/** The outcome of a sync the shell started by itself. */
export interface SyncErrorEvent {
  accountId: number;
  error: { kind: ErrorKind; message: string } | null;
}

export interface OlderReport {
  stored: number;
  /** Every message of the folder is now stored. */
  complete: boolean;
}

export interface Identity {
  id: number;
  name: string | null;
  email: string;
  /** The signature as sanitized HTML; empty for none. */
  htmlSignature: string;
  /** The signature for replies and forwards, kept on this device; null when never chosen. */
  replySignature: ReplySignature | null;
}

/** `same`: the new-message signature; `none`: no signature; `own`: `html`. */
export type ReplySignatureMode = "same" | "none" | "own";

/** Which signature replies and forwards get (card p2-sig-01). */
export interface ReplySignature {
  mode: ReplySignatureMode;
  /** Sanitized HTML of an own signature; empty otherwise. */
  html: string;
}

/** What an item of the Templates folder is for (card ux-57). */
export type TemplateKind = "template" | "quick-text";

export interface Template {
  id: number;
  accountId: number;
  kind: TemplateKind;
  name: string;
  /** Empty for a quick text. */
  subject: string;
  /** Sanitized HTML; pictures are `data:` URLs. */
  html: string;
  /** Recipient fields as typed, empty for a quick text. */
  to: string;
  cc: string;
  bcc: string;
  /** For a quick text: typing it and a space inserts the text. */
  trigger: string | null;
  /** Milliseconds since the Unix epoch. */
  updated: number;
}

export interface TemplateInput {
  kind: TemplateKind;
  name: string;
  subject: string;
  html: string;
  to: string;
  cc: string;
  bcc: string;
  trigger: string | null;
}

export interface TemplatesState {
  templates: Template[];
  /** Items whose save is waiting for the server. */
  pending: number[];
  /** Why the last save was refused. */
  error: string | null;
}

export interface ImportedTemplates {
  imported: number;
  skipped: number;
}

export interface SignatureState {
  /** Identities whose signature save is waiting for the server. */
  pending: number[];
  /** Why the last save was refused. */
  error: string | null;
}

/** `forwardAttachment` attaches the original as `message/rfc822` (card p4-22). */
export type ReplyMode = "reply" | "replyAll" | "forward" | "forwardAttachment";

export interface Draft {
  id: number;
  accountId: number;
  identityId: number | null;
  /** Recipient fields as text: addresses separated by commas. */
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  /** The editor's HTML, as sanitized by the core. */
  bodyHtml: string;
  /**
   * The quoted original as a complete, sanitized document, to be shown only
   * in a sandboxed frame. It is sent below the new text and never edited.
   */
  quote: string | null;
  /**
   * The same original made ready for the editor by the core, for "Edit
   * original" (card ux-91, D89); null without a quote.
   */
  quoteEditable?: string | null;
  /**
   * The original's remote pictures may be loaded in the composer (card
   * ux-134, D115); missing or false shows a box in their place. They are
   * sent either way.
   */
  showRemotePictures?: boolean;
  /** A reply or forward (it has a quote or `References`); missing means as `quote`. */
  isReply?: boolean;
  /** Queued for sending; the content can no longer change. */
  sending: boolean;
  /** The receipts the message asks for (card p4-14); missing means none. */
  receipts?: Receipts;
  /** The importance the message is sent with (card ux-21, D67); missing means normal. */
  importance?: Importance;
  /** Written in plain text (card ux-97, D96): sent with a `text/plain` body only; missing means HTML. */
  plainText?: boolean;
  /** The sensitivity the message is sent with (card ux-97, D96); missing means normal. */
  sensitivity?: Sensitivity;
  /** Sent on behalf of this address (card p4-16); null or absent for none. */
  onBehalfOf?: Address | null;
  /**
   * Set by `createReply` for a forward that could not take all the original's
   * attachments (card ux-92): what the composer tells the user when it opens.
   */
  notice?: string | null;
}

/** The importance a message is composed with (card ux-21, D67). */
export type Importance = "low" | "normal" | "high";

/**
 * The sensitivity a message is marked with (card ux-97, D96): written as the
 * `Sensitivity` header, a label for the reader only; nothing is enforced.
 */
export type Sensitivity = "normal" | "personal" | "private" | "confidential";

/** The receipts a message asks for when it is sent (card p4-14). */
export interface Receipts {
  read: boolean;
  delivery: boolean;
}

export interface DraftFields {
  identityId: number | null;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  bodyHtml: string;
  /** Missing asks for none. */
  receipts?: Receipts;
  /** Missing is normal. */
  importance?: Importance;
  /** Written in plain text (card ux-97, D96); missing is HTML. */
  plainText?: boolean;
  /** Missing is normal (card ux-97, D96). */
  sensitivity?: Sensitivity;
  /** Send on behalf of this address (card p4-16); null or absent for none. */
  onBehalfOf?: Address | null;
  /** "Edit original" moved the quote into the body: the save drops it (card ux-91, D89). */
  dropQuote?: boolean;
}

/** Settings, Mail, "Read receipts" (card p4-14). */
export type ReceiptPolicy = "ask" | "never" | "always";

/**
 * What became of a read-receipt request when the message was opened: none
 * asked or already answered, the bar is to be shown, a receipt was sent
 * without asking, or the request was marked answered without sending.
 */
export type ReceiptState = "none" | "ask" | "sent" | "ignored";

/**
 * The receipt state with, for `ask`, the addresses the receipt would go to
 * and whether any of them is not the sender's (`elsewhere`).
 */
export interface ReceiptAnswer {
  state: ReceiptState;
  to: string[];
  elsewhere: boolean;
}

export interface ReportLine {
  status: "delivered" | "failed" | "delayed" | "relayed" | "read" | "deleted" | "processed";
  /** The line in English, without the time of a read receipt. */
  text: string;
  /** For a read receipt, the report's date in seconds since the Unix epoch. */
  at: number | null;
}

/** A received delivery report (DSN) or read report (MDN). */
export interface ReportSummary {
  kind: "delivery" | "read";
  lines: ReportLine[];
}

/** A category of the master list (card p4-23): a name and a colour of the calendar palette, 1 to 8. */
export interface CategoryDef {
  name: string;
  colour: number;
}

/** What the follow-up menu sets (card p4-23); a custom reminder is seconds since the Unix epoch. */
export type FollowUpTarget =
  | { kind: "today" | "tomorrow" | "thisWeek" | "nextWeek" | "noDate" | "complete" | "clear" }
  | { kind: "custom"; due: string | null; remindAt: number | null };

/** The user's day: `YYYY-MM-DD`, the zone's offset in minutes east of UTC, and whether quick choices set a reminder. */
export interface DateContext {
  today: string;
  offsetMinutes: number;
  reminders: boolean;
}

export interface OutboxItem {
  draftId: number;
  subject: string;
  to: Address[];
  /** Queued for sending; otherwise only a save is waiting. */
  sending: boolean;
  /** Refused or unconfirmed; waits for Retry or Edit. */
  failed: boolean;
  attempts: number;
  error: string | null;
  errorKind: ErrorKind | null;
  /** Seconds since the epoch: the time chosen for the send, while it is still ahead or the server holds the message. */
  sendAt: number | null;
  /** The server holds the message until `sendAt`; the app need not be running then. */
  held: boolean;
  /** The cancellation of a held send is queued. */
  cancelling: boolean;
}

/** How full an account's mailbox is (card p4-15). */
export interface Quota {
  /** Bytes in use and the hard limit in bytes. */
  used: number;
  limit: number;
  /** Percent of the limit in use, rounded down, at most 100. */
  percent: number;
  /** "near" from 90 percent (or the server's own warning limit); "full" at the limit. */
  level: "ok" | "near" | "full";
}

/** A server that offers quota but sets no limit on the mailbox (card p5-11). */
export interface QuotaUnlimited {
  unlimited: true;
}

export interface DiscoveredServer {
  /** The address to pass to `addAccount`. */
  sessionUrl: string;
  host: string;
  /** How it was found, as a phrase: "a DNS SRV record of your email domain". */
  via: string;
  /**
   * The protocol found, and each server the account would use. The desktop
   * shell sets both; the web shell neither (its server is always JMAP over
   * HTTPS, read from `sessionUrl`).
   */
  protocol?: "jmap" | "imap" | "pop3";
  servers?: FoundServer[];
  /**
   * The user name to sign in with, when it is not the email address (an
   * autoconfig file can name the local part only). Desktop shell only.
   */
  username?: string;
  /** How the provider of the servers found expects the user to sign in (card p5-12). Desktop shell only. */
  signInProfile?: SignInProfile | null;
}

/** One server of a discovered account. */
export interface FoundServer {
  role: "jmap" | "imap" | "pop3" | "smtp";
  host: string;
  port: number;
  security: "https" | "tls" | "starttls";
}

/** How a connection to a mail server is encrypted: TLS from the start, or STARTTLS. */
export type ConnectionSecurity = "tls" | "starttls";

/** The servers of an IMAP account, typed by the user. */
export interface ImapServers {
  imapHost: string;
  imapPort: number;
  imapSecurity: ConnectionSecurity;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: ConnectionSecurity;
}

/**
 * The servers of a POP3 account, typed by the user. With `leaveOnServer`,
 * downloaded messages stay on the server, for `leaveDays` days when that is
 * not zero.
 */
export interface Pop3Servers {
  popHost: string;
  popPort: number;
  popSecurity: ConnectionSecurity;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: ConnectionSecurity;
  leaveOnServer: boolean;
  leaveDays: number;
}

/** The server type of the account settings form, as when adding an account. */
export type ServerKind = "jmap" | "imap" | "pop3";

/** One server of an IMAP or POP3 account in the account settings form. */
export interface ServerFields {
  host: string;
  port: number;
  security: ConnectionSecurity;
}

/** An account's connection settings as the form shows them (card ux-41). Never the password. */
export interface ConnectionSettings {
  kind: ServerKind;
  /** The JMAP server address; empty for the other types. */
  server: string;
  username: string;
  /** The sending address of an IMAP or POP3 account; empty for JMAP. */
  email: string;
  incoming: ServerFields | null;
  outgoing: ServerFields | null;
  leaveOnServer: boolean;
  /** With `leaveOnServer`: days to keep messages on the server, 0 for always. */
  leaveDays: number;
}

export interface AccountSettingsForm {
  settings: ConnectionSettings;
  /** The server types the account may change to; never POP3 from another type. */
  kinds: ServerKind[];
}

/** Signing in to one server during a test of new settings. */
export interface ServerCheck {
  role: "incoming" | "outgoing" | "server";
  protocol: "JMAP" | "IMAP" | "POP3" | "SMTP";
  host: string;
  port: number;
  security: "https" | ConnectionSecurity;
  signedIn: boolean;
  /** Why it failed; `tls`: the server was reached but the connection could not be secured. */
  kind: "auth" | "network" | "tls" | "server" | "other" | null;
  /** What went wrong and what to do. */
  message: string | null;
  /** What the server said about a refused sign-in, as plain text (card p5-12). */
  serverSays?: string | null;
}

export interface SettingsTestReport {
  servers: ServerCheck[];
  /** Once every server signed in: the same mailbox, or a moved one (another server type is always moved). */
  verdict: "same" | "moved" | null;
  movedBecause: "fingerprint" | "missing" | "different" | "nothing" | "protocol" | null;
  /** Features the new server offers that the current one did not, and the other way round. */
  gained: string[];
  lost: string[];
  /** The settings may be saved: every server signed in. A moved mailbox is saved only after the user confirmed the switch. */
  passed: boolean;
  /** For a moved mailbox that is rebuilt: the pending changes as the confirmation lists them. */
  pending?: PendingChanges | null;
  /** For a moved mailbox: the mail that stays on this computer, as local folders. */
  localMail?: { count: number; bytes: number; fromDownloads: boolean } | null;
  /** For a moved mailbox: the size of the stored copy that is downloaded again. */
  storedBytes?: number;
  /** A POP3 account moved to another POP3 server: nothing is rebuilt; choose new mail only or everything. */
  restartDownloads?: boolean;
}

/** The pending changes sorted for a switch to a moved mailbox (D51). */
export interface PendingChanges {
  kept: string[];
  held: string[];
  notMade: string[];
  /** Sends the old server holds for a later time. */
  heldSends: number;
  /** Sends whose outcome on the old server is unknown. */
  unconfirmedSends: number;
}

/** What the user chose in the confirmation of a moved mailbox (D51). */
export interface SaveChoices {
  switchMailbox: boolean;
  /** POP3 on a new POP3 server: download everything there again. */
  downloadAll?: boolean;
  /** Upload local mail to the server once the account has synced. */
  uploadLocal?: boolean;
}

/** Mail on this computer and what a switch left to report (card ux-41). */
export interface LocalMailStatus {
  count: number;
  bytes: number;
  /** Local messages also on the server, once the server's folders are complete. */
  duplicates: number;
  heldWaiting: number;
  heldDropped: number;
  uploadPending: boolean;
}

/** One setting as set and as found by Repair; `key` names the row, the UI words it. */
export interface RepairRow {
  key: "kind" | "server" | "security" | "outgoing" | "outgoingSecurity";
  current: string;
  found: string;
  differs: boolean;
}

export interface RepairReport {
  /** The address discovery was run for. */
  address: string;
  /** Signing in with the current settings, per server. */
  servers: ServerCheck[];
  signedIn: boolean;
  /** The current settings with the found servers in place; null when nothing was found. */
  found: { settings: ConnectionSettings; via: string } | null;
  /** The found settings may be offered to the change form (their server type is one the account may change to). */
  canUse: boolean;
  /** Where discovery looked when it found nothing. */
  tried: string[];
  /** `jmap`: the domain offers a JMAP server where the account has another type. */
  outcome: "match" | "differs" | "jmap" | "none";
  rows: RepairRow[];
}

export interface SettingsSaveOutcome {
  saved: boolean;
  report: SettingsTestReport;
}

export interface Account {
  id: number;
  name: string;
  username: string;
  /** New messages are sent from this account. */
  isDefault: boolean;
  /** The account's server offers calendars; missing means it is not known yet (shown). */
  calendar?: boolean;
  /** Likewise for contacts. */
  contacts?: boolean;
  /** The account's colour, 1 to 8 (`--cal-1` … `--cal-8`); a local preference of the device (D50). */
  colour?: number | null;
  /** Whether the account has a section in the folder pane (D88); absent means it has. A local preference of the device. */
  inPane?: boolean;
  /**
   * `server`: the account signed in through the browser's OAuth flow and
   * signs in again instead of taking a new password (web client only).
   * `oauth`: the account signs in on its provider's page in the system
   * browser (card ux-62, D84; desktop only); Sign in again… replaces the
   * password field, and its servers cannot be changed.
   */
  signIn?: "server" | "oauth";
  /**
   * The account was added although its organization turned sending off
   * (SMTP AUTH, card ux-62): it reads mail, sending fails. Missing means no.
   */
  sendingOff?: boolean;
  /**
   * For a linked account, another user's account shared with this user
   * (cards p4-16, p4-17): the account it is reached through. Absent or null
   * for the user's own accounts.
   */
  parentId?: number | null;
  /** For a linked account: the owner's address, when known. */
  ownerEmail?: string | null;
  /** For a linked account: the owner allows sending on their behalf (cards p4-16, p4-17). */
  sendOnBehalf?: boolean;
  /**
   * The account provides mail (D59). An account without mail, such as a
   * calendar subscription, has no rail icon, no place in the Mail module and
   * no mail pages in Settings. Missing means it does.
   */
  mail?: boolean;
  /** For an account without mail: the host of its address, for Settings. */
  host?: string | null;
  /** For a CalDAV and CardDAV account (card p5-15): its servers, for the Server tab. */
  dav?: DavServers | null;
  /**
   * For a CalDAV and CardDAV account found from a mail account (card p5-15,
   * D83): that mail account's id. Its calendars and address books are shown
   * under the mail account. Null or missing otherwise.
   */
  pairedWith?: number | null;
  /** Such a paired account uses the mail account's password (`paired_secret`). */
  pairedSecret?: boolean;
  /**
   * The account's mail is downloaded (POP3): its folders and mail are on
   * this computer only, and the user creates folders of their own here
   * (card p6-03, D74). Missing means no.
   */
  downloadsMail?: boolean;
  /**
   * The user can create folders on the account (card ux-74): New folder and
   * New subfolder are offered. Missing means every account that provides
   * mail; see `canCreateFolders` in `lib/folderCreate.ts`.
   */
  canCreateFolders?: boolean;
  /**
   * The user can create calendars on the account's server (card ux-80): the
   * empty state offers Create a calendar. Missing means no.
   */
  canCreateCalendars?: boolean;
  /** The user can create address books on the account's server (card ux-80). Missing means no. */
  canCreateAddressBooks?: boolean;
  /** For such an account: copies may be left on the mail server ("Leave messages on the server"). */
  leavesOnServer?: boolean;
  /** How the provider of the account's servers expects the user to sign in (card p5-12); missing for most servers. */
  signInProfile?: SignInProfile | null;
}

/**
 * How a provider expects the user to sign in (card p5-12), reported by the
 * shell from the servers' host names. The UI puts the names into its own
 * sentences and never compares them (invariant 5).
 */
export interface SignInProfile {
  /** "Google didn't accept this password". */
  providerName: string;
  /** "Gmail needs an app password here". */
  serviceName: string;
  /** "not your Google Account password". */
  accountName: string;
  /** "Creating an app password needs 2-Step Verification"; empty for `oauth`. */
  requirement: string;
  /**
   * `app_password`: a password created for one app; `oauth`: the user signs
   * in on the provider's own page in the system browser and no password is
   * asked for (card ux-62, D84; desktop shell only).
   */
  method: "app_password" | "oauth";
  /** The provider's page on creating the password, or for `oauth` its personal mail service; `https:`. */
  helpUrl: string;
}

/**
 * What the OAuth sign-in of a Microsoft 365 or Outlook.com mailbox (card
 * ux-62, D84) is for: adding the account at `server` (the `sessionUrl` of a
 * discovered server whose profile's method is `oauth`) with `email`, or
 * signing an existing account in again.
 */
export type OAuthTarget = { server: string; email: string } | { accountId: number };

/** Why an OAuth sign-in did not complete (D84, "Errors shown to the user"). */
export type OAuthProblem =
  /** The organization requires an administrator's approval; `consentUrl` is the link for them. `afterRequest`: the user already asked and came back. */
  | { kind: "admin_approval"; consentUrl: string }
  /** The user closed the provider's page or declined; `afterRequest` after an admin approval request (try again once approved). */
  | { kind: "cancelled"; afterRequest: boolean }
  /** Five minutes without an answer from the browser. */
  | { kind: "timeout" }
  /** The provider or the loopback address could not be reached. */
  | { kind: "network" }
  /** The user signed in as `signedInAs`, not as `expected`. */
  | { kind: "wrong_account"; signedInAs: string; expected: string }
  /** IMAP refused the token: turned off, or no mailbox. `personal`: a personal account (Outlook.com keeps IMAP off by default). */
  | { kind: "imap_off"; personal: boolean; serverSays?: string | null }
  /** IMAP accepted the token but SMTP AUTH is turned off; the account can be added without sending. */
  | { kind: "smtp_off"; serverSays?: string | null }
  /** The shell has no OAuth client registered (a build without a client id). */
  | { kind: "not_configured" }
  | { kind: "other"; message: string };

/** The browser came back: the user signed in as `signedInAs`, or a problem. */
export type OAuthStep = { ok: true; signedInAs: string } | { ok: false; problem: OAuthProblem };

/** The mailbox check and the stored account, or a problem. */
export type OAuthFinish = { ok: true; account: Account } | { ok: false; problem: OAuthProblem };

/** Choices for {@link CoreBridge.finishOAuthSignIn}. */
export interface OAuthFinishOptions {
  /** Add the address the user signed in as, after `wrong_account` (adding only). */
  useSignedIn?: boolean;
  /** Add the account although sending is turned off, after `smtp_off` (adding only). */
  withoutSending?: boolean;
}

/** How a CalDAV and CardDAV server was found (card p5-15). */
export type DavVia = "srv" | "well-known" | "mail-host" | "manual";

/** What discovery found from an address or URL (card p5-15). */
export interface DavDiscovery {
  status: "found" | "none" | "google";
  /** The address's domain, or the host of the URL entered. */
  domain: string;
  /** The calendars' host, when found. */
  calHost: string | null;
  /** The contacts' host, when found. */
  cardHost: string | null;
  via: DavVia | null;
  /** The mail server's host, when found there. */
  mailHost: string | null;
  /** Where discovery looked, in order: the DNS records of a domain, or a URL. */
  looked: { dns: string | null; url: string | null }[];
}

/** What Add sends for a CalDAV and CardDAV account (card p5-15). */
export interface NewDavAccount {
  address: string;
  /** The server URL entered, when the user entered one. */
  url: string | null;
  /** The hosts the sheet showed; the password goes nowhere else. */
  hosts: string[];
  /** A user name other than the address, when entered. */
  username: string | null;
  /** Empty with `samePassword`. */
  password: string;
  /** The mail account to pair the new account with (card p5-15, slice 3). */
  pairedWith?: number | null;
  /** Use that mail account's password: the shell copies it into the new account's own item. */
  samePassword?: boolean;
  /**
   * "Create a calendar and an address book on the server" (card ux-80): after
   * the first refresh, each kind the server has none of and can create gets one.
   */
  createMissing?: boolean;
}

/** A create of a calendar or address book the server refused (card ux-80). */
export interface RefusedCreate {
  operationId: number;
  kind: "calendar" | "contacts";
  name: string;
  /** In a few words, for "Couldn't create <name>: <reason>." */
  reason: string;
}

/** The servers of a CalDAV and CardDAV account after a test, a save or Repair (card p5-15). */
export interface DavServerCheck {
  calendars: string | null;
  contacts: string | null;
  /** They differ from the stored ones. */
  changed: boolean;
}

/** A CalDAV and CardDAV account's refresh (card p5-15, `cal-calendars-dav`). */
export interface DavSyncState {
  accountId: number;
  /** A refresh is running. */
  syncing: boolean;
  /** Nothing was stored yet: the first refresh. */
  first: boolean;
  /** The kind of the last refresh's failure (`auth`, `network`, `other`), or null. */
  error: string | null;
  /** When the last refresh started (milliseconds since the epoch): "Checked 10:38" (card ux-80). */
  checkedAt?: number | null;
}

/** A CalDAV and CardDAV account's servers (card p5-15). */
export interface DavServers {
  calendars: string | null;
  contacts: string | null;
  /** The address the server was found from. */
  address: string;
  via: DavVia;
}

/** What a published calendar holds, from a test fetch (card l-01). */
export interface SubscriptionPreview {
  /** The calendar's own name, when the file gives one. */
  name: string | null;
  /** Its colour as `#rrggbb`, when the file gives one. */
  colour: string | null;
  /** Events in the file; a recurring series counts once. */
  events: number;
  /** How often it is refreshed, in minutes. */
  refreshMinutes: number;
  /** The host the address names. */
  host: string;
}

/** Outlook's permission levels offered by the Share dialog. */
export type SharePreset = "reviewer" | "editor" | "owner";

/** One row of a "Shared with" list, read from the local store. */
export interface ShareRow {
  principalId: string;
  name: string;
  email: string | null;
  /** Null when the rights match no preset ("Custom"). */
  preset: SharePreset | null;
  /** The change is still waiting for the server. */
  pending: boolean;
}

/** A person, group, resource or place from the server's directory. */
export interface Principal {
  id: string;
  name: string;
  email: string | null;
  kind: "individual" | "group" | "resource" | "location" | "other";
}

/** A principal of the organization's directory, from the store (card p4-21). */
export interface DirectoryEntry extends Principal {
  description: string | null;
}

/** The cached directory serving an account (card p4-21). */
export interface Directory {
  /** `unknown` before the first listing. */
  state: "listed" | "refused" | "unsupported" | "unknown";
  /** When it was read, milliseconds since the Unix epoch. */
  refreshedAt: number | null;
  /** Every listed principal by name, the user's own address left out. */
  entries: DirectoryEntry[];
}

/** One folder, calendar or address book someone shares with the user. */
export interface SharedItem {
  name: string;
  preset: SharePreset | null;
}

/** What a linked account shares with the user, for Settings, Accounts. */
export interface LinkedSummary {
  accountId: number;
  name: string;
  ownerEmail: string | null;
  folders: SharedItem[];
  calendars: SharedItem[];
  addressBooks: SharedItem[];
}

export type MailboxRole = "inbox" | "sent" | "drafts" | "trash" | "junk" | "archive" | "snoozed";

export interface Mailbox {
  id: number;
  name: string;
  role: MailboxRole | null;
  parentId: number | null;
  total: number | null;
  unread: number | null;
  /** Every message of the folder is stored; nothing older to load. */
  listComplete: boolean;
  /** The user may only read the folder's mail (cards p4-16, p4-17). */
  readOnly?: boolean;
  /** The user may share the folder. */
  canShare?: boolean;
  /** The folder's rights; null or absent when the server reports none. */
  rights?: string[] | null;
  /**
   * How far the folder's message list is downloaded, when the account fills
   * every folder in the background (D49); null or absent when it uses
   * `loadOlder` instead.
   */
  backfill?: { stored: number; done: boolean } | null;
  /** The folder is only on this computer (card ux-41, D51): "On this computer" or one of its folders. */
  local?: boolean;
  /**
   * The server's own name, set by the UI when `name` is the one shown for the
   * folder's role (card ux-28, D87) and differs from it.
   */
  serverName?: string;
}

/**
 * An account's offline mail (card ux-36, D49); sizes in bytes. `downloads`
 * is an account that keeps its mail on this computer in full (POP3): nothing
 * to set.
 */
export interface OfflineMail {
  kind: "offline" | "downloads";
  /** Months of mail whose contents are downloaded ahead; 0 for all mail. */
  windowMonths: number;
  /** The storage limit in MiB; null for no limit. */
  cacheMb: number | null;
  bodyBytes: number;
  /** The text kept for search, apart from the limit. */
  searchBytes: number;
  /** Messages stored, never more than the server's total for a folder. */
  stored: number;
  total: number;
  /** Every folder's list is complete. */
  complete: boolean;
  state: OfflineState;
  /** On battery: the battery slows the chosen speed (never Fast). */
  slow: boolean;
  /** How fast the background downloads (card perf-07, D109). */
  speed: DownloadSpeed;
  /** Mail received before this time (Unix seconds) is not downloaded ahead because the limit was reached. */
  cutAt: number | null;
  /** The server can search message contents. */
  serverSearch: boolean;
}

/** The background download speed of an account (card perf-07, D109). */
export type DownloadSpeed = "fast" | "standard" | "slow";

export type OfflineState = "complete" | "downloading" | "waiting" | "waiting-network" | "slow-down" | "low-power" | "metered";

/** A folder's coverage after a page of the background download (D49). */
export interface MailCoverage {
  accountId: number;
  mailboxId: number;
  /** Messages of the folder in the store. */
  stored: number;
  /** Messages of the folder on the server, when known. */
  total: number | null;
  /** Every message of the folder is in the store. */
  done: boolean;
}

/** What deleting a folder does (card p4-19). */
export type FolderDeletion = "deletedItems" | "permanently";

/** What the message list is sorted by (card p4-19). */
export type SortKey = "date" | "from" | "subject" | "size" | "flagged";

/** A unified view across accounts (card ux-38, D50). */
export type UnifiedViewName = "inboxes" | "unread" | "flagged";

/**
 * Which messages the list shows (card ux-20, D57): by read state, flagged,
 * addressed to the account (its address in To or Cc) or with an attachment.
 * A conversation is unread when any of its messages in the folder is, and
 * matches the others when any of them does.
 */
export type ReadFilter = "all" | "unread" | "read" | "flagged" | "toMe" | "attachments";

export interface ListSort {
  key: SortKey;
  descending: boolean;
  /** The list filter; absent means all. */
  read?: ReadFilter;
  /**
   * Messages that pass the filter Unread or Read, and the Unread view,
   * whatever their read state: those the user marked while the list is open
   * (card ux-132, D114). A conversation with one of them is listed too.
   */
  held?: number[];
}

/** Narrows a search; every field that is set must hold. Dates are seconds since the Unix epoch. */
export interface SearchFilters {
  mailboxId?: number | null;
  /** Part of the sender's name or address. */
  from?: string | null;
  /** Part of a recipient's (To) name or address. */
  to?: string | null;
  /** Part of the subject. */
  subject?: string | null;
  flagged?: boolean;
  hasAttachment?: boolean;
  unread?: boolean;
  /** Messages that pass `unread` although they are read (card ux-132, D114); never saved with a search. */
  held?: number[];
  /** Received at or after this time. */
  after?: number | null;
  /** Received before this time. */
  before?: number | null;
  /** Has this category (card p4-23). */
  category?: string | null;
}

/** One place a search with a scope looks (card ux-42, slice 6, D68). */
export interface SearchTarget {
  accountId: number;
  /** Only this folder of the account; null for every folder. */
  mailboxId: number | null;
}

export interface Address {
  name: string | null;
  email: string;
}

export interface EmailRow {
  id: number;
  subject: string | null;
  from: Address[];
  /** Seconds since the Unix epoch. */
  receivedAt: number | null;
  unread: boolean;
  flagged: boolean;
  /** Replied to or forwarded (card p4-19); missing means not. */
  answered?: boolean;
  forwarded?: boolean;
  preview: string | null;
  /**
   * Only on conversation rows: the messages of the conversation that are in
   * the folder, and how many of them are unread. The row's other fields are
   * those of the newest of them.
   */
  count?: number;
  unreadCount?: number;
  /** Category names in lower case (card p4-23); missing means none. */
  categories?: string[];
  /** The follow-up's due date, `YYYY-MM-DD`, while flagged. */
  due?: string | null;
  /** The follow-up was marked complete. */
  complete?: boolean;
  /** The conversation is muted (card p4-22). */
  muted?: boolean;
  /** Pinned: listed first in its folders (card ux-56). */
  pinned?: boolean;
  /** When a snoozed message comes back, seconds since the Unix epoch (card ux-56). */
  snoozedUntil?: number | null;
  /** The `To` addresses, shown instead of the sender in Sent and Drafts (card ux-15). */
  to?: Address[];
  /**
   * The message has a file attached (not a picture in the body); on a
   * conversation row, any of its messages in the folder (card ux-18).
   */
  hasAttachment?: boolean;
  /** The message is in a Sent or Drafts folder, for search results (card ux-15). */
  inSentOrDrafts?: boolean;
  /** The message has the `$draft` keyword (card ux-15). */
  draft?: boolean;
  /** Marked high or low by its sender (card ux-21, D67); missing means normal. */
  importance?: "high" | "low";
  /** The account that holds the message; only on rows of a unified view (card ux-38, D50). */
  accountId?: number;
  /** The folders that hold the message; only on message rows of a unified view (card ux-132). */
  mailboxIds?: number[];
}

/** A message file opened in the viewer (card p4-20). */
export interface EmlFile {
  /** Names the open file for the other calls; never a path. */
  token: string;
  name: string;
  size: number;
  message: Message;
}

/** What happens when something is dropped on the window. */
export type FileDropEvent =
  | { type: "over" }
  | { type: "leave" }
  | { type: "opened"; file: EmlFile }
  | { type: "error"; message: string };

/** Pictures dragged from outside the app over the window (see `onPictureDrop`). */
export type PictureDropEvent =
  | { type: "over"; x: number; y: number }
  | { type: "leave" }
  | { type: "dropped"; x: number; y: number; files: File[] }
  /** The files refused as pictures, attached instead; as in `AttachmentDropEvent`. */
  | { type: "attached"; attachments: DraftAttachment[]; failed: string[] };

/** Files other than pictures dragged from outside the app over a composer (see `onAttachmentDrop`). */
export type AttachmentDropEvent =
  | { type: "over" }
  | { type: "leave" }
  /** `attachments` is the draft's list afterwards; `failed` holds the reason for each file not attached. */
  | { type: "attached"; attachments: DraftAttachment[]; failed: string[] };

/** What importing an opened message file did. */
export interface EmlImportResult {
  outcome: "imported" | "exists" | "paused";
  /** For `paused`, why. */
  message: string | null;
}

/** A contacts or calendar export that was written. */
export interface ExportedFile {
  name: string;
  count: number;
}

/** Progress of a mail export, and its end. */
export interface ExportProgress {
  mailboxId: number;
  state: "running" | "done" | "cancelled" | "failed";
  done: number;
  /** The folder's total as the last sync found it; 0 when unknown. */
  total: number;
  /** Messages that could not be read. */
  skipped: number;
  /** The file name, once done. */
  name: string | null;
  error: string | null;
}

export interface Message {
  subject: string | null;
  from: Address[];
  to: Address[];
  cc: Address[];
  /** Seconds since the Unix epoch. */
  date: number | null;
  text: string | null;
  /**
   * `text` in parts with its addresses as links (card ux-140); only for a
   * message without HTML whose text has an address, while the setting is on.
   */
  textSegments?: TextSegment[];
  /**
   * A complete, sanitized HTML document with its own Content Security
   * Policy, to be shown only in a sandboxed frame.
   */
  html: string | null;
  /** Remote images and style references removed by the sanitizer, trackers not included. */
  blockedRemote: number;
  /** Trackers removed in every mode (card ux-60, D64); absent from older answers, read as none. */
  trackersBlocked?: number;
  /** The trackers' hosts, deduplicated, at most ten. Untrusted text from the message. */
  trackerHosts?: string[];
  /** The number of different tracker hosts, also beyond the ten listed. */
  trackerHostTotal?: number;
  /** The reader's remote-image policy, so the pane knows whether to offer "Show images". */
  remotePolicy: RemoteImagesPolicy;
  /** What was decided for this message; absent from older answers, read as blocked when references were removed. */
  images?: ImagesState;
  /** Whether "Always from" choices may be offered (false on the web, and for one's own reply or forward, D116). */
  trust?: boolean;
  /** The sender's domain when "Always from @domain" may be offered (never a public mail provider). */
  trustDomain?: string | null;
  attachments: Attachment[];
  /** How to leave the list the message came from (card ux-59); never for junk mail. */
  unsubscribe?: Unsubscribe | null;
  /** Marked high or low by its sender (card ux-21, D67); missing means normal. */
  importance?: "high" | "low";
  /** The sensitivity its sender marked (card ux-97, D96); missing means normal. */
  sensitivity?: Exclude<Sensitivity, "normal">;
  /** The web links of the body shown (card ux-101, D97); absent from older answers. */
  links?: MessageLink[];
}

/** A part of a plain-text body (card ux-140). */
export interface TextSegment {
  text: string;
  /** Makes the part a link: a web or `mailto:` address, or the stand-in of a suspicious link. */
  href?: string;
}

/** Why a link of a message asks before it opens (card ux-101), in the order the warning lists them. */
export type LinkReason = "userinfo" | "mismatch" | "numeric" | "punycode" | "junk";

/**
 * A web link of a message body, as the core classified it (card ux-101,
 * D97). Hosts and the user name come from the message: untrusted text.
 */
export interface MessageLink {
  /** The `href` the document carries: the real address, or a stand-in on `nomailer-link.invalid` for a suspicious link. */
  href: string;
  /** The address the browser opens. */
  url: string;
  /** The host as people read it (punycode decoded). */
  host: string;
  /** The host as the browser opens it. */
  asciiHost: string;
  /** The registrable domain within `host`; absent for an IP address. */
  registrable?: string;
  /** The host the link text shows, when it names another site. */
  shownHost?: string;
  /** The user name before `@` in the address. */
  userinfo?: string;
  /** Empty when the link opens straight away. */
  reasons: LinkReason[];
}

/**
 * What Unsubscribe does (card ux-59): `oneClick` sends the list's RFC 8058
 * request (desktop only), `mail` queues a message to the list, `page` opens
 * the list's page in the browser.
 */
export type UnsubscribeKind = "oneClick" | "mail" | "page";

export interface Unsubscribe {
  kind: UnsubscribeKind;
  /** Where the action goes: a host name or a mail domain. */
  domain: string;
  /** For `mail`: the recipient, subject and body of the message sent, all shown in the confirmation. */
  to?: string | null;
  subject?: string | null;
  body?: string | null;
}

export interface SyncReport {
  full: boolean;
  stored: number;
  removed: number;
}

export interface AutoReplyFields {
  enabled: boolean;
  /** Milliseconds since the Unix epoch; null means from now on. */
  from: number | null;
  /** Milliseconds since the Unix epoch; null means until switched off. */
  until: number | null;
  /** Empty lets the server choose the subject. */
  subject: string;
  /** Plain text. */
  message: string;
}

export interface AutoReplies extends AutoReplyFields {
  supported: boolean;
  /** The server holds a formatted (HTML) version, which saving replaces. */
  hasHtml: boolean;
  /** A save is waiting for the server. */
  pending: boolean;
  /** Why the last save was refused. */
  error: string | null;
}

export type ConditionKind = "from" | "to" | "cc" | "subject" | "attachment";

export interface RuleCondition {
  kind: ConditionKind;
  /** The text to look for; empty for `attachment`. */
  text: string;
}

export interface Rule {
  name: string;
  enabled: boolean;
  /** All of them must hold; none means every message. */
  conditions: RuleCondition[];
  markRead: boolean;
  flag: boolean;
  /** `delete` moves to the Trash folder. */
  action: "keep" | "move" | "delete";
  /** The folder path of a `move`. */
  folder: string;
  /** Later rules do not run on a message this rule matched. */
  stop: boolean;
}

export interface RuleRun {
  /** Messages of the folder the rule matches. */
  matched: number;
  /** Messages whose changes were queued (zero for a count). */
  changed: number;
  /** Messages a change was refused for. */
  failed: number;
}

/** One rule of the server's script, in order (D72). */
export interface RuleRow {
  /** The block of the script this rule is; sent back with a save. */
  block: number;
  /** From Roundcube's `# rule:[name]` comment; "Unnamed rule" without one. */
  name: string;
  enabled: boolean;
  /** The rule, when the editor can change it; null for one only webmail can. */
  rule: Rule | null;
  /** What it does, in a line (from the core, for any rule). */
  summary: string;
  /** Why it is read-only. */
  reason: string | null;
  /** It can be switched on or off here. */
  canToggle: boolean;
  /** Another program wrote it ("Created in webmail"). */
  webmail: boolean;
  /** The server changed or added it while the user was editing. */
  changed: boolean;
  /** For a read-only rule, what its view shows (card ux-68); absent from shells that do not send it. */
  parts?: RuleParts | null;
}

/**
 * A read-only rule split for its view (card ux-68): the conditions and
 * actions the editor can show, and the rest as the Sieve text of that part,
 * as written. The text is untrusted: shown as text, never as markup.
 */
export interface RuleParts {
  /** What the editor can show; no conditions and "keep" when it shows none. */
  rule: Rule;
  /** Tests the editor cannot show, each as written. */
  otherConditions: string[];
  /** Actions the editor cannot show, each as written. */
  otherActions: string[];
  /** The whole command, when it is not one `if` with one block. */
  whole: string | null;
  /** What "Duplicate as new rule" leaves out, in phrases. */
  notCopied: string[];
  /** It has a condition or an action a copy keeps. */
  copyable: boolean;
}

/** What the user changed in a save the server's changes stopped. */
export interface RulesChangeSummary {
  edited: string[];
  added: string[];
  deleted: string[];
  turnedOn: string[];
  turnedOff: string[];
  moved: boolean;
  blocked: boolean;
  /** Rules the user changed that webmail changed too. */
  overlap: string[];
}

/** "Apply my changes again": the server's new script with the user's changes on top, not saved. */
export interface RulesConflict {
  base: string;
  expected: string | null;
  rows: RuleRow[];
  blocked: string[];
  mine: RulesChangeSummary;
}

/** A row of a save: an existing rule kept (switched by `enabled`) when `rule` is null, else the editor's rule. */
export interface RuleEdit {
  block: number | null;
  enabled: boolean;
  rule: Rule | null;
}

export interface Rules {
  supported: boolean;
  /** The name of the server's script the rules are in; null before there is one. */
  script: string | null;
  /** The script text the rows belong to; sent back with a save. */
  base: string;
  /** What the server is expected to hold; sent back with a save. */
  expected: string | null;
  rows: RuleRow[];
  /** Folder paths a rule can move messages to. */
  folders: string[];
  /** The role of each of `folders`, in the same order; absent from shells that do not send it (card p6-03). */
  folderRoles?: (MailboxRole | null)[];
  /** What separates folder names in a path; "/" when absent. */
  folderSeparator?: string;
  /** Blocked senders, in lower case (card p4-19). */
  blocked: string[];
  /** The server's automatic-reply script is active; it is shown read-only and replacing it needs agreement. */
  reserved: { name: string; text: string } | null;
  /** A script nomailer cannot read; shown read-only. */
  unreadable: { name: string; text: string } | null;
  /** A save is waiting for the server. */
  pending: boolean;
  /** Why the last save was refused. */
  error: string | null;
  /** The last save was not made because the script changed in webmail. */
  conflict: RulesConflict | null;
  /** The rules run on this computer as mail is downloaded and are not synced (POP accounts; card p6-02, D73). */
  local: boolean;
  /** For local rules: the server's webmail filters that move mail out of the Inbox, read-only; empty when they cannot be read. */
  webmailFilters: WebmailFilter[];
  /**
   * Local rules that run on new mail the server already holds, while NoMailer is open, and make their
   * changes on the server through the queue (IMAP accounts whose server keeps no rules; card p5-14, D82).
   * Absent from shells that do not send it.
   */
  arrival?: boolean;
  /** Rules kept on this computer that no longer run, since the server now keeps rules (D82); read-only. */
  kept?: RuleRow[];
  /** Whether the server keeps rules is not known yet (card p5-14); absent means no. */
  checking?: boolean;
}

/** What Run rules now counted or did (card p5-14). */
export interface LocalRulesRun {
  /** Stored messages looked at. */
  total: number;
  /** Messages the chosen rules change. */
  matched: number;
  /** Messages whose changes were queued; zero for a count. */
  changed: number;
  /** Messages a change was refused for. */
  failed: number;
}

/** A catch-up in which rules moved mail that arrived while NoMailer was closed (card p5-14, D82). */
/** How far the changes of Run rules now got, in messages (card p5-14). */
export interface RulesProgress {
  accountId: number;
  done: number;
  total: number;
}

export interface RulesSorted {
  accountId: number;
  /** The account's name. */
  account: string;
  moved: number;
  folders: { name: string; count: number }[];
}

/** A server filter that keeps mail from a POP account (card p6-02, D73). */
export interface WebmailFilter {
  name: string;
  summary: string;
}

export interface PstFolder {
  key: string;
  parent: string | null;
  name: string;
  depth: number;
  /** Items of every kind. */
  items: number;
  mailItems: number;
  /** What the folder holds. */
  kind: "mail" | "calendar" | "contacts" | "other";
  /** For `other`, the folder type (tasks, notes…). */
  otherKind: string | null;
}

export interface PstPreview {
  token: string;
  name: string;
  size: number;
  format: "Unicode" | "ANSI";
  /** Parents before children; the first is the top of the file. */
  folders: PstFolder[];
}

export type ImportState = "running" | "paused" | "done";

export interface ImportJob {
  id: number;
  accountId: number;
  /** What the job reads: a PST file, an opened message, local mail, or another account's folder (card ux-61). Missing means `pst`. */
  kind?: "pst" | "eml" | "upload" | "copy";
  /** For a copy: the account the folder is copied from. */
  sourceAccountId?: number | null;
  name: string;
  size: number;
  target: string;
  state: ImportState;
  /** Running in this app run; a `running` job that is not active was interrupted. */
  active: boolean;
  error: string | null;
  total: number;
  done: number;
  failed: number;
  skipped: number;
}

export interface ImportProgress {
  job: number;
  state: ImportState;
  active: boolean;
  total: number;
  done: number;
  failed: number;
  skipped: number;
  folder: number;
  folders: number;
  folderName: string;
  /** The server is limiting or unavailable; the import waits and retries. */
  waiting: boolean;
}

export interface ImportFolderReport {
  path: string;
  kind: "mail" | "events" | "contacts";
  selected: boolean;
  sourceItems: number;
  imported: number;
  skipped: number;
  failed: number;
  waiting: number;
  serverTotal: number | null;
  error: string | null;
  classes: { state: string; class: string; count: number }[];
}

export interface ImportReport {
  job: ImportJob;
  folders: ImportFolderReport[];
}

export interface PimFile {
  token: string;
  name: string;
  size: number;
  format: "ics" | "vcf" | "csv";
  kind: "calendar" | "contacts";
}

export interface CsvMapping {
  /** A contact field id, for example `given` or `email1`. */
  field: string;
  /** The column that fills it, or null. */
  column: number | null;
}

export interface PimPreview {
  count: number;
  skipped: { class: string; count: number }[];
  unreadable: number;
  sample: { title: string; detail: string }[];
  csv: { header: string[]; rows: number; mapping: CsvMapping[] } | null;
}

export interface PimRunResult {
  created: number;
  existing: number;
  failed: number;
  skipped: number;
  unreadable: number;
}

export interface GroupRow {
  id: number;
  name: string;
  members: number;
}

export interface AddressBook {
  id: number;
  name: string;
  isDefault: boolean;
  mayWrite: boolean;
  /** The user may share the address book (cards p4-16, p4-17). */
  canShare?: boolean;
  /** Cards that are not groups. */
  contacts: number;
  groups: GroupRow[];
  /** The user created it and the server has not confirmed it yet (card ux-80). */
  creating?: boolean;
  /** Its create waits for the network (card ux-80). */
  waiting?: boolean;
}

export interface ContactRow {
  id: number;
  name: string;
  /** The name parts, for sorting by first or last name; empty when the card has none. */
  given: string;
  surname: string;
  /** Title and organisation, or the first address. */
  subtitle: string;
}

export type EntryLabel = "work" | "home" | "mobile" | "other";

export interface ContactEntry {
  /** Set on an existing entry so properties the form does not edit survive. */
  key?: string | null;
  label: EntryLabel;
  value: string;
}

export interface Birthday {
  day: number;
  month: number;
  year: number | null;
}

export interface ContactInput {
  given: string;
  surname: string;
  title: string;
  organization: string;
  emails: ContactEntry[];
  phones: ContactEntry[];
  addresses: ContactEntry[];
  birthday: Birthday | null;
  notes: string;
  /** The photo was changed in the form (card p4-22); `photo` is then the new `data:` URI, or null to remove it. */
  photoChanged?: boolean;
  /** As read: the photo as a `data:` URI, or null without one. */
  photo?: string | null;
}

export interface Contact extends ContactInput {
  id: number;
  accountId: number;
  isGroup: boolean;
  displayName: string;
  /** For a group, its member contacts. */
  members: ContactRow[];
  bookIds: number[];
  mayWrite: boolean;
  /** A change has not reached the server yet. */
  pending: boolean;
}

export interface Suggestion {
  /** `directory` and `list` come from the organization's directory (card p4-21). */
  kind: "contact" | "group" | "recent" | "directory" | "list";
  name: string | null;
  /** Empty for a group. */
  email: string;
  detail: string | null;
  /** For a group, one address per member. */
  members: Address[];
}
