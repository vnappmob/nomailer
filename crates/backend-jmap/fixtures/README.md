# JMAP fixtures

Responses recorded on 2026-11-20 from a disposable local Stalwart 1.1.1 server
loaded with a small generated mailbox. All addresses use reserved example
domains and all text is generated filler. The files are byte-for-byte what
the server returned. The recording script was not kept; to record again, send
the requests in the table with the same shapes and call ids as the backend.

| File | Request |
|---|---|
| `session.json` | `GET /jmap/session` |
| `mailbox-get.json` | `Mailbox/get` |
| `email-query-get.json` | `Email/query` on the Inbox (limit 3) with `Email/get` by back-reference |
| `email-get.json` | `Email/get` of two ids |
| `email-get-state.json` | `Email/get` with no ids, for the state |
| `email-get-blob.json`, `message-0.eml` | `Email/get` of `blobId`, then the blob download |
| `email-changes-page1.json`, `email-changes-page2.json` | `Email/changes` with `maxChanges` 2, after two messages were marked read, one destroyed and one imported |
| `email-changes-all.json` | The same changes in one call |

Recorded on 2026-11-20 from the reference server used for slice 2 (Stalwart,
a test account with synthetic data), by the opt-in desktop tests with
`NOMAILER_RECORD_DIR` set; every message went to the test account itself. The
host name, account address and domain were replaced with `example.test`;
nothing else was changed.

| File | Request |
|---|---|
| `identity-get.json` | `Identity/get` |
| `email-set-draft.json` | `Email/set` creating the first saved version of a draft |
| `email-set-draft-replace.json` | `Email/set` creating the next version and destroying the previous one |
| `email-submission-set.json` | `Email/set` and `EmailSubmission/set` with `onSuccessUpdateEmail`; the implicit `Email/set` answer shares call id `1` |
| `email-changes-copies.json`, `email-get-copies.json` | `Email/changes` since the checkpoint of a send whose response was lost, then `Email/get` of the created ids: the Sent copy and the delivered copy |
| `email-get-thread.json` | `Email/get` with `threadId` of the Sent copy and the delivered copy of the second reply in a chain of three messages sent to the test account itself (conversation view) |
| `email-set-destroy.json` | `Email/set` destroying a discarded draft |
| `email-set-not-created.json` | `Email/set` creating a draft in a mailbox that does not exist (recorded by hand with `curl` in the same shape) |
| `email-query-text.json` | `Email/query` with a `text` filter for a word of a message's subject, with `Email/get` by back-reference: the delivered copy and the Sent copy (slice 3) |
| `email-set-update.json` | `Email/set` updating one email's keywords (slice 3) |
| `email-set-not-updated.json` | `Email/set` moving an email to a mailbox that does not exist (slice 3) |
| `email-set-destroy-email.json` | `Email/set` destroying one email (slice 3) |

Recorded on 2026-11-21 from the same reference server with `curl` (P1 push),
from its EventSource with `types=Email,Mailbox`, `closeafter=no` and
`ping=30`. Nothing was changed; the stream carries no host name or address.

| File | Contents |
|---|---|
| `eventsource.txt` | A ping; the state change after a keyword was set on one email (from an earlier stream); then the three state changes while the opt-in push test sent a message to the test account itself |
| `eventsource-pim.txt` | A ping; the state changes of a stream that asked for the mail, calendar and contact types while an event and a contact card were created and destroyed, a calendar created, and a draft created (2026-11-22; the types and order as the server sent them, state strings replaced) |

Recorded on 2026-11-21 from the same reference server with `curl` (P2,
automatic replies), as the test account, which had the response switched off
at the start and was switched off again afterwards.

| File | Contents |
|---|---|
| `vacation-get-off.json` | `VacationResponse/get` of the `singleton` as a new account has it: off, no dates, no text |
| `vacation-set.json` | `VacationResponse/set` switching it on with a dated window, a subject and a plain-text body |
| `vacation-get-enabled.json` | `VacationResponse/get` after that update |
| `vacation-set-invalid.json` | `VacationResponse/set` with a string for `isEnabled`: `notUpdated` with `invalidProperties` |

Recorded on 2026-11-21 from the same reference server with `curl` (P2,
signatures), as the test account, whose signature was empty at the start and
was set to empty again afterwards. The host name and address were replaced
with `example.test`; nothing else was changed.

| File | Contents |
|---|---|
| `identity-set-signature.json` | `Identity/set` updating `textSignature` and `htmlSignature` of the identity |
| `identity-get-signature.json` | `Identity/get` of that identity after the update |
| `identity-set-invalid.json` | `Identity/set` with a number for `textSignature`: `notUpdated` with `invalidProperties` |
| `identity-set-not-found.json` | `Identity/set` of an id the account does not have: `notUpdated` with `notFound` |

Hand-written, not recorded:

| File | Why |
|---|---|
| `email-changes-cannot-calculate.json` | The reference server answered every invalid or unknown state with `invalidArguments`; this error was not produced against it. The shape follows RFC 8620 section 5.2. |
| `email-get-copies-draft.json` | `email-get-copies.json` reduced to its first copy, with `$draft` added: a copy left by a submission that failed. Not produced against the server. |

Recorded on 2026-11-21 from the same reference server by the opt-in attachment
test (`NOMAILER_RECORD_DIR`), with a test account and a synthetic file. The
responses contain no host name or address; nothing was changed.

| File | Request |
|---|---|
| `upload.json` | `POST` of a blob to the session's `uploadUrl` (P1, attachments) |
| `email-set-draft-attachments.json` | `Email/set` creating a draft whose `bodyStructure` is `multipart/mixed` with two uploaded blobs |

Recorded on 2026-11-21 from the pre-production reference server with a test
account (card p2-03, rules as Sieve), with only blob ids replaced. Each file
is one `SieveScript/get`, `SieveScript/set` or upload response; the script
named `nomailer-rules-recording` was created and removed again.

| File | Request |
|---|---|
| `sieve-list-two.json` | `SieveScript/get` (all ids, `name` and `isActive`) with the server's own, inactive `vacation` script and a second, active one |
| `sieve-upload.json` | `POST` of a Sieve script to the session's `uploadUrl` |
| `sieve-set-create.json` | `SieveScript/set` creating a script with `onSuccessActivateScript` |
| `sieve-get-blobid.json` | `SieveScript/get` of one script's `blobId` |
| `sieve-script.sieve` | The script text downloaded through that blob, byte for byte |
| `sieve-set-update.json` | `SieveScript/set` replacing the script's `blobId` |
| `sieve-set-invalid.json` | `SieveScript/set` of a script with a syntax error: `notCreated` with type `invalidScript` (RFC 9661 names it `invalidSieve`) |
| `sieve-destroy-active.json` | `SieveScript/set` destroying the active script: `notDestroyed` with type `scriptIsActive` (RFC 9661: `sieveIsActive`) |
| `sieve-deactivate.json` | `SieveScript/set` with `onSuccessDeactivateScript` alone |
| `sieve-destroy.json` | `SieveScript/set` destroying the deactivated script |

Recorded on 2026-11-21 from the pre-production reference server (Stalwart
1.1.1) with a test account (card p3-06, calendars and contacts), with a
script that sends one method call with call id `0`, in the shapes the
backend sends. The host name and account domain were replaced with
`example.test`; nothing else was changed. The synthetic event and card were
destroyed at the end of the recording.

| File | Request |
|---|---|
| `pim/calendar-get.json` | `Calendar/get`: the account's default calendar |
| `pim/addressbook-get.json` | `AddressBook/get`: the account's default address book |
| `pim/calendarevent-get-state.json` | `CalendarEvent/get` with no ids, for the state |
| `pim/calendarevent-set-create.json` | `CalendarEvent/set` creating a weekly event with a moved and an excluded occurrence, two participants and an alert, `sendSchedulingMessages: false` |
| `pim/calendarevent-query.json` | `CalendarEvent/query` by position with `calculateTotal`, no expansion |
| `pim/calendarevent-get.json` | `CalendarEvent/get` of that event |
| `pim/calendarevent-query-uid.json` | `CalendarEvent/query` with a `uid` filter |
| `pim/calendarevent-set-update.json` | `CalendarEvent/set` updating `title` and `recurrenceOverrides` |
| `pim/calendarevent-changes.json` | `CalendarEvent/changes` since the state before the create |
| `pim/calendarevent-changes-invalid.json` | `CalendarEvent/changes` with a state the server cannot read: `invalidArguments`, not `cannotCalculateChanges` |
| `pim/calendarevent-set-not-updated.json` | `CalendarEvent/set` updating an id that does not exist: `notUpdated` with `notFound` |
| `pim/calendarevent-set-not-created.json` | `CalendarEvent/set` creating an event in a calendar that does not exist: `notCreated` with `invalidProperties` |
| `pim/calendarevent-set-destroy.json` | `CalendarEvent/set` destroying the event |
| `pim/contactcard-get-state.json` | `ContactCard/get` with no ids, for the state |
| `pim/contactcard-set-create.json`, `pim/contactcard-get.json`, `pim/contactcard-set-update.json`, `pim/contactcard-changes.json`, `pim/contactcard-set-destroy.json` | The same steps for one contact card |

Recorded on 2026-11-22 from the same server with the test account (card
p4-03, free/busy), in the shape the backend sends: one request with
`Principal/getAvailability` for the user's own principal (`c`), then
`Principal/query` for a sub-address of the test account and
`Principal/getAvailability` with a back-reference to its first id. Two
synthetic events (one tentative) were created before and destroyed after.
The host name, account and sub-address were replaced with `example.test`
addresses; nothing else was changed.

| File | Request |
|---|---|
| `pim/principal-availability.json` | The user's busy periods (one `confirmed`, one `tentative`), and the query refused with `forbidden` (directory queries disabled); the third response of the recording, a back-referenced `Principal/getAvailability` failing with `invalidArguments`, was removed when the lookup moved to two requests (card p4-21) |
| `pim/principal-availability-lookup.json` | First request of a free/busy lookup with directory queries enabled (card p4-21), recorded 2026-11-23: the user's own busy time and a `Principal/query` by email that finds the room |
| `pim/principal-availability-by-id.json` | Second request: `Principal/getAvailability` with the room's id (no busy time) |

Recorded 2026-11-22 for send later and the quota (cards p4-13, p4-15). The
`email-submission-set-held.json` answer was recorded against the
pre-production server (`EmailSubmission/set` with `HOLDUNTIL`), as were the
shapes of the `EmailSubmission/get` answers (pending, cancelled) and of the
cancel update; the host and account were replaced as above and the files
trimmed to the properties the backend asks for. `email-submission-get-final.json`,
`email-submission-set-cannot-unsend.json` and `quota-get.json` were written by
hand from RFC 8621 section 7 and the example of RFC 9425 section 5.1 (changed
values), because the server was not made to release a message or to hold a
quota.

| File | Request |
|---|---|
| `email-submission-set-held.json` | `Email/set` and `EmailSubmission/set` with `HOLDUNTIL` in the envelope; `sendAt` and `undoStatus` `pending` |
| `email-submission-get-pending.json`, `-canceled.json`, `-final.json` | `EmailSubmission/get` of one submission |
| `email-submission-set-canceled.json`, `-cannot-unsend.json` | `EmailSubmission/set` updating `undoStatus` to `canceled`: accepted and refused |
| `email-set-update-draft.json` | `Email/set` moving the cancelled message back to Drafts |
| `quota-get-empty.json`, `quota-get.json` | `Quota/get` with `ids: null`: no quota set; a count quota, a mailbox quota and a larger domain quota |

Recorded on 2026-11-22 from the pre-production reference server (Stalwart
1.1.1) with two synthetic test accounts for cards p4-16 and p4-17: the first
account (`alice`, account `c`) created a tagged folder and address book and
shared them with the second (`bob`, account `g`); both were deleted
afterwards. Addresses and the host name were replaced with `example.test`;
nothing else was changed.

| File | Request |
|---|---|
| `mailbox-set-share.json` | `Mailbox/set` updating `shareWith/g` of the folder (as the first account) |
| `mailbox-get-owner.json` | `Mailbox/get` of the folder with `myRights` and `shareWith`, as its owner |
| `principal-query.json` | `Principal/query` with the filter `text` |
| `principal-get.json` | `Principal/get` of the id found |
| `principal-directory.json` | The whole directory (card p4-21): `Principal/query` with `calculateTotal` and `Principal/get` by back-reference, recorded 2026-11-23; five principals, all `individual`, among them the synthetic room address with a description. Names, addresses and the room's description were replaced |
| `principal-directory-kinds.json` | Synthetic: a group, a location and a resource, with a `total` larger than the ids returned (a truncated listing) |
| `session-shared.json` | `GET /jmap/session` as the second account, which lists the first with `isPersonal: false` |
| `mailbox-get-shared.json` | `Mailbox/get` on the first account, as the second |
| `addressbook-get-shared.json` | `AddressBook/get` on the first account, as the second |
| `calendar-get-not-shared.json` | `Calendar/get` on the first account, as the second, with no calendar shared (`accountNotSupportedByMethod`) |

Written by hand on 2026-11-23 for the header backfill (card ux-33, D49), in
the shape of the recorded `email-query-get.json`: synthetic ids and times,
not recorded from a server.

| File | Request |
|---|---|
| `email-query-ids-page1.json` | `Email/query` on the Inbox (limit 3, `calculateTotal`) with `Email/get` of `receivedAt` by back-reference; the last two ids share a second |
| `email-query-ids-page2.json` | The next page: `before` one second after that second, `position` 2; both ids are in the same second again, so the listing continues inside it |
| `email-query-ids-page3.json` | The last page: `position` 4, one older id |
| `email-query-count.json` | The reconciliation count (card ux-34): `Email/query` on the Inbox (limit 1, `calculateTotal`) with `Email/get` of no ids, which gives the Email state the count belongs to |
