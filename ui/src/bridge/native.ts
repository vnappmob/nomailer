import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { attachmentDrops, fileDrops, pictureDrops, type WindowListen } from "./dropListeners";
import { nativeCalendar } from "./native-calendar";
import { toBridgeError } from "./errors";
import { textLinksOn } from "../lib/prefs";
import type {
  AccountSettingsForm,
  OAuthFinish,
  OAuthStep,
  OpenTarget,
  TrayCommand,
  TraySettings,
  RepairReport,
  SettingsSaveOutcome,
  LocalMailStatus,
  SettingsTestReport,
  CategoryDef,
  SaveAllResult,
  ReceiptAnswer,
  ReportSummary,
  Account,
  AddressBook,
  LinkedSummary,
  Principal,
  Directory,
  ShareRow,
  Contact,
  ContactRow,
  Suggestion,
  PimSearchResults,
  AutoReplies,
  Rules,
  RulesConflict,
  RuleRun,
  LocalRulesRun,
  RulesSorted,
  RulesProgress,
  DiscoveredServer,
  CoreBridge,
  Draft,
  DraftAttachment,
  EmailRow,
  EmlFile,
  EmlImportResult,
  ExportedFile,
  ExportProgress,
  FileDropEvent,
  PictureDropEvent,
  AttachmentDropEvent,
  EventHit,
  FailedChange,
  RefusedPimChange,
  FolderDeletion,
  ImportJob,
  ImportProgress,
  UpdateOffer,
  UpdateProgress,
  UpdateState,
  ImportReport,
  PstPreview,
  PimFile,
  PimPreview,
  PimRunResult,
  Identity,
  Mailbox,
  Message,
  OlderReport,
  MailCoverage,
  OfflineMail,
  OutboxItem,
  Quota,
  QuotaUnlimited,
  NotifySettings,
  PimChangedEvent,
  Privacy,
  SettingsPage,
  SettingsTopic,
  SignatureState,
  TemplatesState,
  ImportedTemplates,
  SyncErrorEvent,
  SyncReport,
  SubscriptionPreview,
  DavDiscovery,
  DavServerCheck,
  DavSyncState,
  RefusedCreate,
} from "./types";

/** Calls a command that rejects with `{kind, message}` and turns that into a `BridgeError`. */
function invokeChecked<T>(command: string, args: Record<string, unknown>): Promise<T> {
  return invoke<T>(command, args).catch((e: unknown) => Promise.reject(toBridgeError(e)));
}

/**
 * Drag-and-drop events of THIS window only. The global `listen` has the target
 * `Any`, which Tauri delivers events of every window to (checked in `tauri`
 * 2.12.7: `match_any_or_filter` always matches an `Any` listener), so the main
 * window's `.eml` handler also ran for a file dropped on a composer window.
 * A webview-window listener receives only the events emitted to its label.
 */
const windowListen: WindowListen = (event, handler) => getCurrentWebviewWindow().listen(event, handler);

const dropDeps = {
  listen: windowListen,
  invoke: <T>(command: string, args: Record<string, unknown>) => invoke<T>(command, args),
  invokeChecked: <T>(command: string, args: Record<string, unknown>) => invokeChecked<T>(command, args),
  mac: () => /Mac/i.test(navigator.platform),
  scale: () => window.devicePixelRatio,
};

const listenForFileDrops = (handler: (event: FileDropEvent) => void) => fileDrops(dropDeps, handler);
const listenForPictureDrops = (handler: (event: PictureDropEvent) => void, draftId: () => number) =>
  pictureDrops(dropDeps, handler, draftId);
const listenForAttachmentDrops = (handler: (event: AttachmentDropEvent) => void, draftId: () => number) =>
  attachmentDrops(dropDeps, handler, draftId);

/** Bridge for the desktop shell. Each method calls an allow-listed command. */
export const nativeBridge: CoreBridge = {
  coreVersion: () => invoke<string>("core_version"),
  listAccounts: () => invoke<Account[]>("list_accounts"),
  discoverServer: (email) => invoke<DiscoveredServer>("discover_server", { email }),
  addAccount: (server, username, password) =>
    invokeChecked<Account>("add_account", { server, username, password }),
  offersImap: true,
  addImapAccount: (servers, email, username, password) =>
    invokeChecked<Account>("add_imap_account", { servers, email, username, password }),
  addPop3Account: (servers, email, username, password) =>
    invokeChecked<Account>("add_pop3_account", { servers, email, username, password }),
  offersSubscriptions: true,
  previewSubscription: (address) => invokeChecked<SubscriptionPreview>("preview_subscription", { address }),
  addSubscription: (address, name, colour) => invokeChecked<Account>("add_subscription", { address, name, colour }),
  changeSubscriptionAddress: (accountId, address) =>
    invokeChecked<SubscriptionPreview>("change_subscription_address", { accountId, address }),
  refreshSubscription: (accountId) => invokeChecked<SyncReport>("refresh_subscription", { accountId }),
  offersDav: true,
  discoverDav: (address, url) => invokeChecked<DavDiscovery>("discover_dav", { address, url }),
  addDavAccount: (request) => invokeChecked<Account>("add_dav_account", { request }),
  setDavSamePassword: (accountId, same) => invoke<void>("set_dav_same_password", { accountId, same }),
  setDavPairing: (accountId, mailId, samePassword) => invokeChecked<void>("set_dav_pairing", { accountId, mailId, samePassword }),
  changeDavServers: (accountId, calendars, contacts, save) =>
    invokeChecked<DavServerCheck>("change_dav_servers", { accountId, calendars, contacts, save }),
  repairDav: (accountId) => invokeChecked<DavServerCheck>("repair_dav", { accountId }),
  davSyncStates: () => invoke<DavSyncState[]>("dav_sync_states"),
  createCollection: (accountId, kind, name, color) => invoke<number>("create_collection", { accountId, kind, name, color }),
  listRefusedCreates: (accountId) => invoke<RefusedCreate[]>("refused_creates", { accountId }),
  retryCreateCollection: (accountId, operationId) => invoke<number>("retry_create_collection", { accountId, operationId }),
  syncPimOnOpen: (kind) => invokeChecked<number[]>("sync_pim_on_open", { kind }),
  onDavSync: (handler) => listen<DavSyncState>("dav-sync", (event) => handler(event.payload)),
  removeAccount: (accountId) => invoke<void>("remove_account", { accountId }),
  getNotifications: () => invoke<boolean>("get_notifications"),
  setNotifications: (enabled) => invoke<void>("set_notifications", { enabled }),
  renameAccount: (accountId, name) => invoke<void>("rename_account", { accountId, name }),
  setAccountColour: (accountId, colour) => invoke<void>("set_account_colour", { accountId, colour }),
  setAccountInPane: (accountId, inPane) => invoke<void>("set_account_in_pane", { accountId, inPane }),
  setAccountOrder: (accountIds) => invoke<void>("set_account_order", { accountIds }),
  updatePassword: (accountId, password) => invokeChecked<void>("update_password", { accountId, password }),
  startOAuthSignIn: (target) => invokeChecked<void>("start_oauth_sign_in", { target }),
  reopenOAuthSignIn: () => invokeChecked<void>("reopen_oauth_sign_in", {}),
  cancelOAuthSignIn: () => invoke<void>("cancel_oauth_sign_in"),
  waitOAuthSignIn: () => invoke<OAuthStep>("wait_oauth_sign_in"),
  finishOAuthSignIn: (options) => invoke<OAuthFinish>("finish_oauth_sign_in", { options: options ?? {} }),
  accountSettings: (accountId) => invoke<AccountSettingsForm>("account_settings", { accountId }),
  testAccountSettings: (accountId, settings, password) =>
    invokeChecked<SettingsTestReport>("test_account_settings", { accountId, settings, password }),
  repairAccount: (accountId) => invokeChecked<RepairReport>("repair_account", { accountId }),
  changeAccountSettings: (accountId, settings, password, choices) =>
    invokeChecked<SettingsSaveOutcome>("change_account_settings", { accountId, settings, password, choices: choices ?? null }),
  localMailStatus: (accountId) => invoke<LocalMailStatus>("local_mail_status", { accountId }),
  dismissDroppedChanges: (accountId) => invoke<void>("dismiss_dropped_changes", { accountId }),
  setDefaultAccount: (accountId) => invoke<void>("set_default_account", { accountId }),
  getPrivacy: () => invoke<Privacy>("get_privacy"),
  setRemoteImages: (policy) => invoke<void>("set_remote_images", { policy }),
  allowImagesFrom: (email) => invoke<void>("allow_images_from", { email }),
  removeAllowedSender: (email) => invoke<void>("remove_allowed_sender", { email }),
  allowImagesFromDomain: (domain) => invoke<void>("allow_images_from_domain", { domain }),
  removeAllowedDomain: (domain) => invoke<void>("remove_allowed_domain", { domain }),
  getNotifySettings: () => invoke<NotifySettings>("get_notify_settings"),
  setNotifyFolders: (accountId, folderIds) => invoke<void>("set_notify_folders", { accountId, folderIds }),
  setDockBadge: (enabled) => invoke<void>("set_dock_badge", { enabled }),
  getTraySettings: () => invoke<TraySettings>("get_tray_settings"),
  setTraySettings: (shown, details) => invoke<void>("set_tray_settings", { shown, details }),
  previewProblemReport: () => invoke<string>("preview_problem_report"),
  saveProblemReport: (text, about, description) =>
    invoke<string | null>("save_problem_report", { text, about: about ?? null, description: description ?? null }),
  supportContact: () => invoke<string>("support_contact"),
  setSupportContact: (address) => invoke<void>("set_support_contact", { address }),
  sendProblemReport: (message) => invoke<number>("send_problem_report", { message }),
  openReportProblem: () => invoke<void>("open_report_problem"),
  listMailboxes: (accountId) => invoke<Mailbox[]>("list_mailboxes", { accountId }),
  listEmails: (mailboxId, offset, limit, sort) =>
    invoke<EmailRow[]>("list_emails", { mailboxId, offset, limit, sort: sort ?? null }),
  listConversations: (mailboxId, offset, limit, read, sort) =>
    invoke<EmailRow[]>("list_conversations", { mailboxId, offset, limit, read: read ?? null, sort: sort ?? null }),
  listConversation: (emailId) => invoke<EmailRow[]>("list_conversation", { emailId }),
  unifiedViews: true,
  copyFolders: true,
  listViewEmails: (view, accountIds, offset, limit, sort) =>
    invoke<EmailRow[]>("list_view_emails", { view, accountIds, offset, limit, sort: sort ?? null }),
  listViewConversations: (accountIds, offset, limit, read, sort) =>
    invoke<EmailRow[]>("list_view_conversations", { accountIds, offset, limit, read: read ?? null, sort: sort ?? null }),
  syncAccount: (accountId, options) =>
    invokeChecked<SyncReport>("sync_account", { accountId, all: options?.all ?? true }),
  syncDue: (accountId) => invoke<boolean>("sync_due", { accountId }),
  loadMessage: (emailId, showImages) => invoke<Message>("load_message", { emailId, showImages, textLinks: textLinksOn() }),
  listIdentities: (accountId) => invoke<Identity[]>("list_identities", { accountId }),
  createDraft: (accountId) => invoke<Draft>("create_draft", { accountId }),
  createAddressDraft: (address, emailId, accountId) => invoke<Draft>("create_address_draft", { address, emailId, accountId }),
  createReply: (emailId, mode) => invoke<Draft>("create_reply", { emailId, mode }),
  loadDraft: (draftId) => invoke<Draft>("load_draft", { draftId }),
  saveDraft: (draftId, fields) => invoke<void>("save_draft", { draftId, fields }),
  sendDraft: (draftId, fields, sendAt) => invoke<void>("send_draft", { draftId, fields, sendAt: sendAt ?? null }),
  unscheduleDraft: (draftId) => invoke<"editable" | "queued">("unschedule_draft", { draftId }),
  delayedSendLimit: (accountId) => invoke<number | null>("delayed_send_limit", { accountId }),
  receiptState: (emailId, policy, outsideDomain) =>
    invoke<ReceiptAnswer>("receipt_state", { emailId, policy, outsideDomain }),
  answerReceipt: (emailId, send) => invoke<void>("answer_receipt", { emailId, send }),
  reportSummary: (emailId) => invoke<ReportSummary | null>("report_summary", { emailId }),
  deliveryReceipts: (accountId) => invoke<boolean>("delivery_receipts", { accountId }),
  setCategory: (emailId, name, on) => invoke<void>("set_category", { emailId, name, on }),
  setFollowUp: (emailId, target, context) => invoke<void>("set_follow_up", { emailId, target, context }),
  getCategoryList: (accountId) => invoke<CategoryDef[]>("get_category_list", { accountId }),
  setCategoryList: (accountId, list) => invoke<void>("set_category_list", { accountId, list }),
  accountQuota: (accountId) => invoke<Quota | QuotaUnlimited | null>("account_quota", { accountId }),
  moveDraft: (draftId, accountId, fields) => invoke<Draft>("move_draft", { draftId, accountId, fields }),
  discardDraft: (draftId) => invoke<void>("discard_draft", { draftId }),
  reopenDraft: (draftId) => invoke<void>("reopen_draft", { draftId }),
  retryDraft: (draftId) => invoke<void>("retry_draft", { draftId }),
  draftForEmail: (emailId) => invoke<number | null>("draft_for_email", { emailId }),
  listOutbox: (accountId) => invoke<OutboxItem[]>("list_outbox", { accountId }),
  setRead: (emailId, read) => invoke<void>("set_read", { emailId, read }),
  setFlagged: (emailId, flagged) => invoke<void>("set_flagged", { emailId, flagged }),
  moveEmail: (emailId, fromMailboxId, toMailboxId) =>
    invoke<void>("move_email", { emailId, fromMailboxId, toMailboxId }),
  deleteEmail: (emailId) => invoke<void>("delete_email", { emailId }),
  moveConversation: (emailId, fromMailboxId, toMailboxId) =>
    invoke<void>("move_conversation", { emailId, fromMailboxId, toMailboxId }),
  deleteConversation: (emailId, mailboxId) =>
    invoke<void>("delete_conversation", { emailId, mailboxId }),
  setConversationFlagged: (emailId, mailboxId, flagged) =>
    invoke<void>("set_conversation_flagged", { emailId, mailboxId, flagged }),
  destroyEmail: (emailId) => invoke<void>("destroy_email", { emailId }),
  listFailedChanges: (accountId) => invoke<FailedChange[]>("list_failed_changes", { accountId }),
  listRefusedPimChanges: (accountId) => invoke<RefusedPimChange[]>("list_refused_pim_changes", { accountId }),
  dismissRefusedPimChange: (accountId, id) => invoke<void>("dismiss_refused_pim_change", { accountId, id }),
  dismissChange: (accountId, operationId) =>
    invoke<void>("dismiss_change", { accountId, operationId }),
  retryChange: (accountId, operationId) => invoke<void>("retry_change", { accountId, operationId }),
  searchLocal: (accountId, text, filters) =>
    invoke<EmailRow[]>("search_local", { accountId, text, filters: filters ?? null }),
  searchLocalIn: (targets, text, filters) =>
    invoke<EmailRow[]>("search_local_in", { targets, text, filters: filters ?? null }),
  searchServer: (accountId, text, filters) =>
    invoke<EmailRow[]>("search_server", { accountId, text, filters: filters ?? null }),
  createMailbox: (accountId, name, parentId) =>
    invoke<Mailbox>("create_mailbox", { accountId, name, parentId }),
  renameMailbox: (mailboxId, name) => invoke<void>("rename_mailbox", { mailboxId, name }),
  moveMailbox: (mailboxId, parentId) => invoke<void>("move_mailbox", { mailboxId, parentId }),
  folderDeletion: (mailboxId) => invoke<FolderDeletion>("folder_deletion", { mailboxId }),
  deleteMailbox: (mailboxId) => invoke<FolderDeletion>("delete_mailbox", { mailboxId }),
  markMailboxRead: (mailboxId) => invoke<void>("mark_mailbox_read", { mailboxId }),
  emptyMailbox: (mailboxId) => invoke<void>("empty_mailbox", { mailboxId }),
  markJunk: (emailId, fromMailboxId, junk) => invoke<void>("mark_junk", { emailId, fromMailboxId, junk }),
  unsubscribe: (emailId, kind, domain) => invoke<void>("unsubscribe", { emailId, kind, domain }),
  blockSender: (accountId, address) => invoke<void>("block_sender", { accountId, address }),
  unblockSender: (accountId, address) => invoke<void>("unblock_sender", { accountId, address }),
  loadOlder: (mailboxId) => invoke<OlderReport>("load_older", { mailboxId }),
  focusMailbox: (mailboxId, atEnd) =>
    invoke<void>("focus_mailbox", { mailboxId, atEnd: atEnd ?? false }),
  offlineMail: (accountId, detail) =>
    invoke<OfflineMail | null>("offline_mail", { accountId, detail: detail ?? false }),
  setBodyPolicy: (accountId, windowMonths, cacheMb) =>
    invoke<void>("set_body_policy", { accountId, windowMonths, cacheMb }),
  setDownloadSpeed: (accountId, speed) => invoke<void>("set_download_speed", { accountId, speed }),
  onMailCoverage: (handler) => listen<MailCoverage>("mail-coverage", (event) => handler(event.payload)),
  getAutoReplies: (accountId) => invoke<AutoReplies>("get_auto_replies", { accountId }),
  setAutoReplies: (accountId, fields) => invoke<void>("set_auto_replies", { accountId, fields }),
  dismissAutoRepliesFailure: (accountId) =>
    invoke<void>("dismiss_auto_replies_failure", { accountId }),
  getSignatureState: (accountId) => invoke<SignatureState>("get_signature_state", { accountId }),
  setSignature: (accountId, identityId, html, reply) =>
    invoke<void>("set_signature", { accountId, identityId, html, reply: reply ?? null }),
  dismissSignatureFailure: (accountId) => invoke<void>("dismiss_signature_failure", { accountId }),
  getTemplates: (accountId) => invoke<TemplatesState>("get_templates", { accountId }),
  saveTemplate: (accountId, templateId, input) =>
    invoke<number>("save_template", { accountId, templateId, input }),
  deleteTemplate: (templateId) => invoke<void>("delete_template", { templateId }),
  dismissTemplateFailure: (accountId) => invoke<void>("dismiss_template_failure", { accountId }),
  exportTemplate: (templateId) => invoke<string | null>("export_template", { templateId }),
  importTemplates: (accountId) => invoke<ImportedTemplates | null>("import_templates", { accountId }),
  getRules: (accountId) => invoke<Rules>("get_rules", { accountId }),
  setRules: (accountId, base, expected, rows, replaceReserved) =>
    invoke<{ conflict: RulesConflict | null }>("set_rules", { accountId, base, expected, edit: { rows }, replaceReserved }),
  dismissRulesFailure: (accountId) => invoke<void>("dismiss_rules_failure", { accountId }),
  countRuleMatches: (mailboxId, rule) => invoke<RuleRun>("count_rule_matches", { mailboxId, rule }),
  runRuleNow: (mailboxId, rule) => invoke<RuleRun>("run_rule_now", { mailboxId, rule }),
  runLocalRules: (accountId, blocks, folder, subfolders, run) =>
    invoke<LocalRulesRun>("run_local_rules", { accountId, blocks, folder, subfolders, run }),
  deleteKeptRules: (accountId) => invoke<void>("delete_kept_rules", { accountId }),
  onRulesSorted: (handler) => listen<RulesSorted>("rules-sorted", (event) => handler(event.payload)),
  onRulesProgress: (handler) => listen<RulesProgress>("rules-progress", (event) => handler(event.payload)),
  onMailChanged: (handler) => listen<number>("mail-changed", (event) => handler(event.payload)),
  onPimChanged: (handler) => listen<PimChangedEvent>("pim-changed", (event) => handler(event.payload)),
  onMenuCommand: (handler) => windowListen<string>("menu-command", (event) => handler(event.payload)),
  setMenuState: (enabled) => invoke<void>("set_menu_state", { enabled }),
  setTrayStatus: (offline, hour12) => invoke<void>("set_tray_status", { offline, hour12 }),
  onTrayCommand: (handler) =>
    windowListen<{ action: TrayCommand }>("tray-command", (event) => handler(event.payload.action)),
  windowReady: (dark) => invoke<void>("window_ready", { dark }),
  onSyncError: (handler) => listen<SyncErrorEvent>("sync-error", (event) => handler(event.payload)),
  saveAttachment: (emailId, index, open) =>
    invoke<string | null>("save_attachment", { emailId, index, open }),
  saveAllAttachments: (emailId, indexes) =>
    invoke<SaveAllResult | null>("save_all_attachments", { emailId, indexes }),
  // The shell answers with the raw bytes (an ArrayBuffer), not JSON (card p4-22).
  attachmentData: async (emailId, index) =>
    new Uint8Array(await invoke<ArrayBuffer>("attachment_data", { emailId, index })),
  eventAttachmentData: async (eventId, key) =>
    new Uint8Array(await invoke<ArrayBuffer>("event_attachment_data", { eventId, key })),
  saveEventAttachment: (eventId, key, _name, open) =>
    invoke<string | null>("save_event_attachment", { eventId, key, open }),
  showsOfficeFiles: true,
  openOfficeFile: (file, name) => invokeChecked<void>("open_office_file", { file, name }),
  saveDraftAttachment: (draftId, attachmentId, open) =>
    invokeChecked<string | null>("save_draft_attachment", { draftId, attachmentId, open }),
  muteConversation: (emailId, muted) => invoke<void>("mute_conversation", { emailId, muted }),
  snoozeEmail: (emailId, mailboxId, until, conversation) =>
    invoke<void>("snooze_email", { emailId, mailboxId, until, conversation }),
  unsnoozeEmail: (emailId) => invoke<void>("unsnooze_email", { emailId }),
  // The shell wakes snoozed mail on its own timer and after each sync.
  wakeSnoozed: async () => 0,
  shellWakesSnoozed: true,
  pinEmail: (emailId, mailboxId, pinned, conversation) =>
    invoke<void>("pin_email", { emailId, mailboxId, pinned, conversation }),
  contactPhotos: (addresses) => invoke<Record<string, string>>("contact_photos", { addresses }),
  draftAttachmentData: async (draftId, attachmentId) =>
    new Uint8Array(await invoke<ArrayBuffer>("draft_attachment_data", { draftId, attachmentId })),
  listDraftAttachments: (draftId) =>
    invoke<DraftAttachment[]>("list_draft_attachments", { draftId }),
  attachFiles: (draftId) => invoke<DraftAttachment[]>("attach_files", { draftId }),
  attachFileData: (draftId, name, data) =>
    invoke<DraftAttachment[]>("attach_pasted_file", data, {
      headers: { "x-draft-id": String(draftId), "x-file-name": encodeURIComponent(name) },
    }),
  onAttachmentDrop: (handler, draftId) => listenForAttachmentDrops(handler, draftId),
  attachImage: (draftId, name, data) =>
    invoke<DraftAttachment[]>("attach_image", data, {
      headers: { "x-draft-id": String(draftId), "x-file-name": encodeURIComponent(name) },
    }),
  printPage: () => invokeChecked<void>("print_window", {}),
  saveEml: (emailId) => invokeChecked<string | null>("save_eml", { emailId }),
  canDragOut: true,
  backfillOnScroll: false,
  dragMessages: (emailIds) => invokeChecked<void>("drag_messages", { emailIds }),
  dragAttachment: (emailId, index) => invokeChecked<void>("drag_attachment", { emailId, index }),
  openEmlFile: () => invokeChecked<EmlFile | null>("eml_pick", { textLinks: textLinksOn() }),
  onFileDrop: (handler) => listenForFileDrops(handler),
  onPictureDrop: (handler, draftId) => listenForPictureDrops(handler, draftId),
  renderEml: (token, showImages) => invokeChecked<Message>("eml_render", { token, showImages, textLinks: textLinksOn() }),
  saveEmlAttachment: (token, index, open) =>
    invokeChecked<string | null>("eml_attachment", { token, index, open }),
  saveEmlCopy: (token) => invokeChecked<string | null>("eml_save_copy", { token }),
  closeEml: (token) => invokeChecked<void>("eml_close", { token }),
  importEml: (token, mailboxId) =>
    invokeChecked<EmlImportResult>("eml_import", { token, mailboxId }),
  uploadLocalFolder: (accountId, folderId, targetId, keepCopy) =>
    invoke<number>("upload_local_folder", { accountId, folderId, targetId, keepCopy }),
  uploadLocalEmails: (accountId, emailIds, targetId, keepCopy) =>
    invoke<number>("upload_local_emails", { accountId, emailIds, targetId, keepCopy }),
  copyFolderToAccount: (folderId, includeSubfolders, targetAccountId, targetParentId) =>
    invoke<number>("copy_folder_to_account", { folderId, includeSubfolders, targetAccountId, targetParentId }),
  removeLocalDuplicates: (accountId) => invoke<number>("remove_local_duplicates", { accountId }),
  exportContacts: (accountId, addressBookId, contactIds) =>
    invokeChecked<ExportedFile | null>("export_contacts", { accountId, addressBookId, contactIds }),
  exportCalendar: (accountId, calendarId) =>
    invokeChecked<ExportedFile | null>("export_calendar", { accountId, calendarId }),
  exportMailbox: (mailboxId) => invokeChecked<string | null>("export_mailbox", { mailboxId }),
  cancelExport: () => invokeChecked<void>("cancel_export", {}),
  onExportProgress: (handler) =>
    listen<ExportProgress>("export-progress", (event) => handler(event.payload)),
  hasMessageWindow: true,
  openMessageWindow: (emailId) => invokeChecked<void>("open_message", { emailId }),
  closeMessageWindow: () => invokeChecked<void>("close_message", {}),
  hasComposerWindow: true,
  framesOpenMailAddresses: /Mac/i.test(navigator.platform),
  openComposer: (draftId, open) => invoke<void>("open_composer", { draftId, open: open ?? null }),
  closeComposer: () => invoke<void>("close_composer"),
  onComposerCloseRequested: (handler) => windowListen<null>("composer-close-requested", () => handler()),
  onComposerClosed: (handler) => listen("composer-closed", () => handler()),
  removeAttachment: (draftId, attachmentId) =>
    invoke<DraftAttachment[]>("remove_attachment", { draftId, attachmentId }),
  importPickPst: () => invoke<PstPreview | null>("import_pick_pst"),
  importStart: (token, accountId, folders, target, calendarTarget, contactsTarget) =>
    invoke<number>("import_start", {
      token,
      accountId,
      folders,
      target,
      calendarTarget: calendarTarget ?? null,
      contactsTarget: contactsTarget ?? null,
    }),
  importPimPick: (kind) => invoke<PimFile | null>("import_pim_pick", { kind }),
  importPimPreview: (token, encoding, mapping) =>
    invoke<PimPreview>("import_pim_preview", {
      token,
      encoding: encoding ?? null,
      mapping: mapping ?? null,
    }),
  importPimRun: (token, accountId, collectionId, newName, encoding, mapping) =>
    invoke<PimRunResult>("import_pim_run", {
      token,
      accountId,
      collectionId,
      newName,
      encoding: encoding ?? null,
      mapping: mapping ?? null,
    }),
  importJobs: () => invoke<ImportJob[]>("import_jobs"),
  importStop: (jobId) => invoke<void>("import_stop", { jobId }),
  importResume: (jobId) => invoke<void>("import_resume", { jobId }),
  importDiscard: (jobId) => invoke<void>("import_discard", { jobId }),
  importReport: (jobId) => invoke<ImportReport>("import_report", { jobId }),
  onImportProgress: (handler) =>
    listen<ImportProgress>("import-progress", (event) => handler(event.payload)),
  settings: { window: true, hiddenPages: [], hidden: [], passwordsKept: "keychain" },
  openSettings: (page) => invoke<void>("open_settings", { page: page ?? null }),
  onSettingsPage: (handler) =>
    windowListen<SettingsPage>("settings-page", (event) => handler(event.payload)),
  settingsChanged: (topic) => invoke<void>("settings_changed", { topic }),
  onSettingsChanged: (handler) =>
    listen<SettingsTopic>("settings-changed", (event) => handler(event.payload)),
  openLicences: () => invoke<void>("open_licences"),
  openLink: (url) => invoke<void>("open_link", { url }),
  openMailLink: (url) => invokeChecked<void>("open_mail_link", { url }),
  followFrameLink: (href) => invoke<void>("follow_frame_link", { url: href }),
  // This window only: another window showing the same message must not ask too.
  onMailLink: (handler) => windowListen<string>("mail-link", (e) => handler(e.payload)),
  onMailAddress: (handler) => windowListen<string>("mail-address", (e) => handler(e.payload)),
  openMailAddress: (address) => invokeChecked<void>("open_mail_address", { address }),
  logUiError: (line) => invoke<void>("log_ui_error", { line }),
  openDevtools: () => invoke<void>("open_devtools"),
  showCharacterPalette: () => invoke<boolean>("show_character_palette"),
  getUpdateState: () => invoke<UpdateState>("get_update_state"),
  setUpdateChannel: (channel) => invoke<void>("set_update_channel", { channel }),
  checkForUpdate: () => invoke<UpdateOffer | null>("check_for_update"),
  installUpdate: () => invoke<void>("install_update"),
  onUpdateProgress: (handler) =>
    listen<UpdateProgress>("update-progress", (event) => handler(event.payload)),
  calendar: nativeCalendar,
  oauth: null,
  folderShares: (mailboxId) => invoke<ShareRow[]>("folder_shares", { mailboxId }),
  collectionShares: (collectionId) => invoke<ShareRow[]>("collection_shares", { collectionId }),
  shareFolder: (mailboxId, principalId, preset) =>
    invoke<void>("share_folder", { mailboxId, principalId, preset }),
  shareCollection: (collectionId, principalId, preset) =>
    invoke<void>("share_collection", { collectionId, principalId, preset }),
  searchPrincipals: (accountId, text) => invoke<Principal[]>("search_principals", { accountId, text }),
  directoryList: (accountId) => invoke<Directory>("directory_list", { accountId }),
  refreshDirectory: (accountId) => invoke<Directory>("refresh_directory", { accountId }),
  sharedWithMe: (accountId) => invoke<LinkedSummary[]>("shared_with_me", { accountId }),
  onAccountsChanged: (handler) => listen("accounts-changed", () => handler()),
  onQueueChanged: (handler) => listen("queue-changed", () => handler()),
  onOpenMessage: (handler) => windowListen<OpenTarget>("open-message", (event) => handler(event.payload)),
  listAddressBooks: (accountId) => invoke<AddressBook[]>("list_address_books", { accountId }),
  listContacts: (accountId, bookId, query) =>
    invoke<ContactRow[]>("list_contacts", { accountId, bookId, query }),
  getContact: (contactId) => invoke<Contact>("get_contact", { contactId }),
  findContact: (accountId, email) => invoke<Contact | null>("find_contact", { accountId, email }),
  createContact: (accountId, bookId, input) =>
    invoke<number>("create_contact", { accountId, bookId, input }),
  updateContact: (contactId, input) => invoke<void>("update_contact", { contactId, input }),
  deleteContact: (contactId) => invoke<void>("delete_contact", { contactId }),
  createGroup: (accountId, bookId, name) =>
    invoke<number>("create_group", { accountId, bookId, name }),
  renameGroup: (groupId, name) => invoke<void>("rename_group", { groupId, name }),
  setGroupMembers: (groupId, memberIds) =>
    invoke<void>("set_group_members", { groupId, memberIds }),
  dismissSuggestion: (accountId, email) => invoke<void>("dismiss_suggestion", { accountId, email }),
  suggestRecipients: (accountId, query) =>
    invoke<Suggestion[]>("suggest_recipients", { accountId, query }),
  contactRecentMail: (contactId, limit) =>
    invoke<EmailRow[]>("contact_recent_mail", { contactId, limit }),
  contactUpcomingEvents: (contactId, zone, limit) =>
    invoke<EventHit[]>("contact_upcoming_events", { contactId, zone, limit }),
  searchPim: (accountId, query, zone) =>
    invoke<PimSearchResults>("search_pim", { accountId, query, zone }),
};
export const bridge = nativeBridge;
