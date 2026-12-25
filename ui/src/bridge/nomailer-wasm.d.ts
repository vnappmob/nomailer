// Types of the package that scripts/build-web.sh generates from crates/wasm
// with wasm-bindgen. Written by hand so the UI type-checks without building
// it. Every function except coreVersion and the set…Handler and
// setPageVisible functions returns JSON text, or rejects with a user-facing
// message.
declare module "nomailer-wasm" {
  type Json = string;
  export default function init(): Promise<unknown>;
  export function coreVersion(): string;
  export function listAccounts(): Json;
  export function setAccountInPane(accountId: number, inPane: boolean): Json;
  export function setAccountOrder(accountIds: Float64Array): Json;
  export function setAccountColour(accountId: number, colour: number): Json;
  export function discoverServer(email: string): Promise<Json>;
  export function addAccount(server: string, username: string, password: string): Promise<Json>;
  export function addAccountOauth(server: string, username: string): Promise<Json>;
  export function setTokenProvider(provider: ((rejected?: string | null) => Promise<string>) | null): void;
  export function removeAccount(accountId: number): Promise<Json>;
  export function listMailboxes(accountId: number): Json;
  export function listEmails(mailboxId: number, offset: number, limit: number, sort: string | undefined): Json;
  export function listConversations(mailboxId: number, offset: number, limit: number, read: string | undefined, sort: string | undefined): Json;
  export function listConversation(emailId: number): Json;
  export function syncAccount(accountId: number): Promise<Json>;
  export function loadMessage(emailId: number, showImages?: boolean, textLinks?: boolean): Promise<Json>;
  export function listIdentities(accountId: number): Json;
  export function suggestRecipients(accountId: number, query: string): Json;
  export function dismissSuggestion(accountId: number, email: string): Json;
  export function createDraft(accountId: number): Json;
  export function createAddressDraft(address: string, emailId?: number, accountId?: number): Json;
  export function createReply(emailId: number, mode: string): Promise<Json>;
  export function loadDraft(draftId: number): Json;
  export function saveDraft(draftId: number, fields: string): Json;
  export function sendDraft(draftId: number, fields: string, sendAt?: number): Json;
  export function unscheduleDraft(draftId: number): Json;
  export function delayedSendLimit(accountId: number): Json;
  export function receiptState(emailId: number, policy: string, outsideDomain: boolean): Json;
  export function answerReceipt(emailId: number, send: boolean): Json;
  export function unsubscribe(emailId: number, kind: string, domain: string): Json;
  export function reportSummary(emailId: number): Json;
  export function deliveryReceipts(accountId: number): Json;
  export function setCategory(emailId: number, name: string, on: boolean): Json;
  export function setFollowUp(emailId: number, target: string, context: string): Json;
  export function accountQuota(accountId: number): Json;
  export function moveDraft(draftId: number, accountId: number, fields: string): Json;
  export function discardDraft(draftId: number): Json;
  export function reopenDraft(draftId: number): Json;
  export function retryDraft(draftId: number): Json;
  export function draftForEmail(emailId: number): Json;
  export function listOutbox(accountId: number): Json;
  export function listDraftAttachments(draftId: number): Json;
  export function draftAttachmentData(draftId: number, attachmentId: number): Uint8Array;
  export function addAttachment(draftId: number, name: string, data: Uint8Array): Json;
  export function attachmentRoom(draftId: number): number;
  export function fetchRaw(emailId: number): Promise<{ name: string; data: Uint8Array }>;
  export function renderRaw(data: Uint8Array, showImages?: boolean, textLinks?: boolean): Json;
  export function rawAttachment(
    data: Uint8Array,
    index: number,
  ): { name: string; contentType: string; data: Uint8Array };
  export function importMessage(mailboxId: number, data: Uint8Array): Promise<Json>;
  export function exportContacts(
    accountId: number,
    addressBookId: number | undefined,
    contactIds: number[] | undefined,
  ): { name: string; count: number; text: string };
  export function exportCalendar(
    accountId: number,
    calendarId: number | undefined,
  ): { name: string; count: number; data: Uint8Array };
  export function mboxEntry(emailId: number, sender: string, receivedAt: number): Promise<Uint8Array | null>;
  export function mboxInfo(mailboxId: number): { name: string; total: number };
  export function removeAttachment(draftId: number, attachmentId: number): Json;
  export function getSignatureState(accountId: number): Json;
  export function setSignature(accountId: number, identityId: number, html: string, reply?: string): Json;
  export function dismissSignatureFailure(accountId: number): Json;
  export function getTemplates(accountId: number): Json;
  export function saveTemplate(accountId: number, templateId: number | undefined, input: string): Json;
  export function deleteTemplate(templateId: number): Json;
  export function dismissTemplateFailure(accountId: number): Json;
  export function exportTemplate(templateId: number): { name: string; data: Uint8Array };
  export function importTemplate(accountId: number, data: Uint8Array): Json;
  export function setRead(emailId: number, read: boolean): Json;
  export function setFlagged(emailId: number, flagged: boolean): Json;
  export function moveEmail(emailId: number, fromMailboxId: number | undefined, toMailboxId: number): Json;
  export function deleteEmail(emailId: number): Json;
  export function moveConversation(emailId: number, fromMailboxId: number, toMailboxId: number): Json;
  export function deleteConversation(emailId: number, mailboxId: number): Json;
  export function setConversationFlagged(emailId: number, mailboxId: number, flagged: boolean): Json;
  export function destroyEmail(emailId: number): Json;
  export function listFailedChanges(accountId: number): Json;
  export function dismissChange(accountId: number, operationId: number): Json;
  export function listRefusedPimChanges(accountId: number): Json;
  export function dismissRefusedPimChange(accountId: number, id: number): Json;
  export function retryChange(accountId: number, operationId: number): Json;
  export function updatePassword(accountId: number, password: string): Promise<Json>;
  export function getAutoReplies(accountId: number): Json;
  export function setAutoReplies(accountId: number, fields: string): Json;
  export function dismissAutoRepliesFailure(accountId: number): Json;
  export function getRules(accountId: number): Json;
  export function setRules(
    accountId: number,
    base: string,
    expected: string | undefined,
    edit: string,
    replaceReserved: boolean,
  ): Json;
  export function dismissRulesFailure(accountId: number): Json;
  export function countRuleMatches(mailboxId: number, rule: string): Json;
  export function runRuleNow(mailboxId: number, rule: string): Json;
  export function previewProblemReport(): Json;
  export function logUiError(line: string): Json;
  export function finalProblemReport(text: string, about: string | undefined, description: string | undefined): Json;
  export function sendProblemReport(message: string): Json;
  export function searchServer(accountId: number, text: string, filters: string | undefined): Promise<Json>;
  export function createMailbox(accountId: number, name: string, parentId: number | undefined): Json;
  export function searchLocal(accountId: number, text: string, filters: string | undefined): Json;
  export function renameMailbox(mailboxId: number, name: string): Json;
  export function moveMailbox(mailboxId: number, parentId: number | undefined): Json;
  export function folderDeletion(mailboxId: number): Json;
  export function deleteMailbox(mailboxId: number): Json;
  export function markMailboxRead(mailboxId: number): Json;
  export function emptyMailbox(mailboxId: number): Json;
  export function markJunk(emailId: number, fromMailboxId: number | undefined, junk: boolean): Json;
  export function blockSender(accountId: number, address: string): Json;
  export function unblockSender(accountId: number, address: string): Json;
  export function fetchAttachment(
    emailId: number,
    index: number,
  ): Promise<{ name: string; contentType: string; data: Uint8Array }>;
  export function loadOlder(mailboxId: number): Promise<Json>;
  export function muteConversation(emailId: number, muted: boolean): Json;
  export function snoozeEmail(emailId: number, mailboxId: number | undefined, until: number, conversation: boolean): Json;
  export function unsnoozeEmail(emailId: number): Json;
  export function wakeSnoozed(): Json;
  export function pinEmail(emailId: number, mailboxId: number | undefined, pinned: boolean, conversation: boolean): Json;
  export function contactPhotos(addresses: string): Json;
  export function eventAttachmentData(eventId: number, key: string): Promise<Uint8Array>;
  export function listCalendars(accountId: number): Json;
  export function setCalendarColor(calendarId: number, color: string): Json;
  export function listOccurrences(accountId: number, from: number, until: number, zone: string): Json;
  export function loadEvent(eventId: number, recurrenceId: string | undefined): Json;
  export function createEvent(
    accountId: number,
    calendarId: number,
    fields: string,
    notify: boolean | undefined,
  ): Json;
  export function updateEvent(
    eventId: number,
    recurrenceId: string | undefined,
    scope: string,
    fields: string,
    calendarId: number | undefined,
    notify: boolean | undefined,
  ): Json;
  export function moveEvent(
    eventId: number,
    recurrenceId: string | undefined,
    deltaSeconds: number,
    notify: boolean | undefined,
  ): Json;
  export function deleteEvent(
    eventId: number,
    recurrenceId: string | undefined,
    scope: string,
    notify: boolean | undefined,
  ): Json;
  export function loadInvitation(emailId: number, zone: string): Json;
  export function respondInvitation(emailId: number, response: string): Json;
  export function proposeTime(emailId: number, start: number, end: number): Json;
  export function lookupAvailability(
    accountId: number,
    addresses: string,
    from: number,
    until: number,
    zone: string,
    excludeEventId: number | undefined,
  ): Promise<Json>;
  export function listReminders(zone: string): Json;
  export function dismissReminders(items: string): Json;
  export function snoozeReminders(items: string): Json;
  export function listAddressBooks(accountId: number): Json;
  export function folderShares(mailboxId: number): Json;
  export function collectionShares(collectionId: number): Json;
  export function shareFolder(mailboxId: number, principalId: string, preset: string | undefined): Json;
  export function shareCollection(collectionId: number, principalId: string, preset: string | undefined): Json;
  export function searchPrincipals(accountId: number, text: string): Promise<Json>;
  export function directoryList(accountId: number): Json;
  export function refreshDirectory(accountId: number): Promise<Json>;
  export function sharedWithMe(accountId: number): Json;
  export function listContacts(accountId: number, bookId: number, query: string): Json;
  export function getContact(contactId: number): Json;
  export function findContact(accountId: number, email: string): Json;
  export function createContact(accountId: number, bookId: number, input: string): Json;
  export function updateContact(contactId: number, input: string): Json;
  export function deleteContact(contactId: number): Json;
  export function createGroup(accountId: number, bookId: number, name: string): Json;
  export function renameGroup(groupId: number, name: string): Json;
  export function setGroupMembers(groupId: number, memberIds: Float64Array): Json;
  export function contactRecentMail(contactId: number, limit: number): Json;
  export function contactUpcomingEvents(contactId: number, zone: string, limit: number): Json;
  export function searchPim(accountId: number, query: string, zone: string): Json;
  export function setMailChangedHandler(handler: ((accountId: number) => void) | null): void;
  /** `event` is `{accountId, error}` as JSON text. */
  export function setSyncErrorHandler(handler: ((event: Json) => void) | null): void;
  export function setPageVisible(visible: boolean): void;
}
