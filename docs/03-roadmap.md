# 3. Roadmap

Dates are targets. They assume one full-time maintainer starting on Monday 16 November 2026. Every phase has exit criteria; a phase is not complete until they are met.

## Overview

| Phase | Name | Start | End | Planned weeks |
|---|---|---|---|---|
| P0 | Foundations and technical spikes | 2026-11-16 | 2026-12-06 | 3 |
| P1 | JMAP mail MVP on macOS | 2026-11-20 | 2026-12-20 | 11 (includes a one-week break) |
| P2 | Migration and familiar workflows | 2026-11-21 | 2027-01-10 | 6 |
| P3 | Calendar, contacts and Windows | 2026-11-21 | 2027-02-07 | 8 |
| P4 | Web client → 1.0 | 2026-11-21 | 2027-02-28 | 4 |
| P5 | IMAP + SMTP adapter | 2026-11-21 | 2027-08-22 | 8 |
| P6 | Basic POP3 | 2027-08-23 | 2027-09-05 | 2 |
| P7 | Mobile | 2027-09-06 | late 2027 | about 16 |

Start dates are actual for phases that have started (D31) and planned for the others. End dates are the planned targets. "Planned weeks" is the length the original plan gave each phase.

Early start (D27): from 2026-11-21, work from P2 to P5 that does not depend on unfinished work runs in parallel with the current phase. Started early: the third-party notices file (P2); the calendar and contacts data model, store and server backends without UI (P3; the Windows build waits for the code-signing certificate); the web shell foundation, the core packaged for the browser with an in-memory store (P4); and hardening the IMAP backend from the P0 spike review (P5). End dates, milestones and the 1.0 date were unchanged by D27; on 2026-11-23 the end dates of P1 to P4 and the 1.0 date were brought forward (D45). Each phase still closes only on its own exit criteria.

## Milestones

| Date | Milestone |
|---|---|
| 2026-12-06 | Architecture confirmed by spikes |
| 2026-12-20 | A maintainer uses NoMailer as their main mail client |
| 2026-12-20 | Mail MVP complete |
| 2027-01-10 | Signed macOS installer and PST import |
| 2027-02-07 | Calendar, contacts and meeting invitations; Windows build; pilot users on Windows |
| 2027-02-28 | Web client; **1.0** |
| 2027-08-22 | Works with IMAP mailboxes on servers without JMAP |

## P0 — Foundations and technical spikes (3 weeks)

Purpose: answer every question that could change the architecture before writing production code.

Work:
- Set up a reference server for development and load a 50,000-message sample mailbox.
- Build `jmap-client` for `wasm32`.
- Write a read-only IMAP adapter spike to test the backend traits. Done: the trait fits IMAP with opaque ids and sync states and capabilities for sync scope and change precision (D21).
- Project skeleton: Rust workspace, Tauri shell, Svelte UI, CI for native and WebAssembly targets. Until the repository is published, CI is a script run on the maintainer's machine; the GitHub Actions workflows, including the Windows build of the desktop shell, are written now and enabled on publication (D13, D18). From publication they also build the shell for Linux and make releases (D54).
- Send TipTap output to Outlook and Gmail and inspect the rendering. Moved to mail MVP slice 2 (D22).
- Determine how the reference server exposes calendars and contacts, and its OAuth flow for browser clients. Calendars and contacts are done (D14); the browser OAuth flow is partly answered; the end-to-end test moves to P4 (D17) (see [Architecture: P0 findings](02-architecture.md#p0-findings)).
- Evaluate recurrence and time-zone libraries. Done: `ical-rs` is used (D20).
- Decide the contribution model and add `SECURITY.md` with a private reporting channel. Decided and documented (D15); the channel opens when the repository is published on GitHub and private vulnerability reporting is enabled.
- Check that every dependency's licence is compatible with Apache-2.0 distribution; add a licence check to CI.

Updating the architecture document after the spikes is folded into the [mail MVP slice 1 design](02-architecture.md#mail-mvp-slice-1) (D22).

### Current work: mail MVP slices (D22)

From 2026-11-20 the current work is the mail MVP, built as vertical slices that are each usable end to end on macOS before the next starts. It begins P1 work before the P0 exit criteria are met; phase dates are unchanged.

| Slice | Scope | P1 items it covers |
|---|---|---|
| 1 | Read mail: add a JMAP account, mailbox list, message list, reading pane with sanitized HTML; initial and incremental sync without push | 1, 2, part of 3 and 4 |
| 2 | Send mail: the operation queue, compose with TipTap, drafts, reply, reply all and forward with inline quoting, JMAP Submission; includes the TipTap rendering check in Outlook and Gmail | Part of 5, 6 and 7 |
| 3 | Folders, read state, delete to Trash, basic search | Part of 5 and 8 |

P1 items not in a slice (push, virtualized list, attachments, conversation view, multiple accounts, notifications) follow after slice 3, in the P1 order.

Exit criteria:
- Every item in [Architecture: open technical questions](02-architecture.md#open-technical-questions) has a written answer, or a decision-log entry that moves it to a named later phase.
- The architecture document reflects the results.
- The CI script passes on both build targets (D18).

## P1 — JMAP mail MVP on macOS (11 weeks)

macOS is the primary platform until the Windows build in P3 (D13).

Work, in order (from 2026-11-20 the first items are built as the mail MVP slices above, D22). Status on 2026-11-21: items 1 to 10 are built on macOS and tested; "built" means implemented with automated tests, not yet used daily by a maintainer. Each is designed in [Architecture](02-architecture.md#mail-mvp-slice-1) under its slice or `P1:` heading.
1. SQLite store and data model. Built.
2. JMAP backend: a thin JMAP layer over the shell's HTTP abstraction (D12); session, mailboxes, message lists, body fetch. Built.
3. Sync engine: initial sync, incremental sync, push over EventSource. Built.
4. Three-pane UI, virtualized list, sandboxed reading pane. Built.
5. Operation queue: read state, flags, move, delete. Built.
6. Compose: TipTap, attachments, autosaved drafts, JMAP Submission. Built.
7. Reply, reply all, forward, quoting. Built.
8. Search: local FTS5, supplemented by server search. Built.
9. Conversation view. Built, grouped by JMAP thread id.
10. Multiple accounts, system notifications. Built.

Mid-phase milestone, 2026-12-20 (D45; first planned for 2027-01-17): a maintainer switches to NoMailer for daily use, even with items 8–10 outstanding. Not yet reached.

Exit criteria:
- Used as a maintainer's main client for two consecutive weeks.
- Performance targets met on a 50,000-message mailbox.
- Losing the network mid-operation loses no user action.

Status of the exit criteria on 2026-11-22 (card p1-exit-01):

- **Daily use by a maintainer for two weeks:** not yet done; unverified.
- **Performance on a 50,000-message mailbox:** met on the measurements below, on a synthetic mailbox on one Mac (Apple silicon). The store's share comes from `perf_50k` in a release build, on 50,000 messages spread over five folders and on 50,000 in one folder; the UI's share from `ui/e2e/large-folder.spec.ts` in Playwright's WebKit against the stub bridge, with two 50,000-row folders; memory from the debug desktop app opened on the spread mailbox. Both tests now fail when a step misses its budget. Two misses were found and fixed: a folder's conversation list sorted the whole folder for every page (97 ms for the first 200 conversations of a 50,000-message folder, now under 1 ms from an index, store schema version 10), and each page loaded while scrolling took longer as the list grew (175 ms at 45,000 rows, now about 30 ms at any length).

  | Target | Measured |
  |---|---|
  | Launch to visible message list, under 1 s | Store: 1.3 ms to open the database and read the first 200 conversations. UI: first rows 185 to 200 ms after navigation in the Vite development server. Desktop app: the UI asked for its first sync 237 ms after the shell logged its start, which it does once the first page is read. Not measured: the time from a click on the app icon to pixels on screen. |
  | Switching folders, under 100 ms | Store: 0.7 ms for 200 conversations, 0.1 ms for 200 messages. UI: 18 to 33 ms from the click to the other folder's rows painted. |
  | First local search result, under 300 ms | Store and core: 0.2 to 28 ms for 200 results (a common word, a rare word, a prefix, a word only in bodies, two words, unread only). The UI's share of a search is not measured. |
  | Idle memory use, under 300 MB | 96 MB footprint (shell 29 MB, WebKit content 48 MB, GPU 13 MB, networking 6 MB; 232 MB resident) one minute after launch, debug build, first page shown, offline. Not measured: a release build, and memory after scrolling through all 50,000 rows. |
  | No stated target | Scrolling: a page of 200 conversations at most 4 ms in the store, about 30 ms in the UI up to 50,000 rows; a jump to any position 33 ms; selecting a row 20 to 30 ms. Opening a message (conversation, 60 KB HTML body, sanitizing): 1.1 ms. The store's share of a sync that brings one new and one changed message with 500 changes queued: 20 ms. A background refresh with all 50,000 rows shown: 62 ms in the store, 79 ms in the UI. |

  Unverified: other machines, the bridge between the shell and the webview with large pages, and the desktop app's WKWebView (the UI numbers come from Playwright's WebKit).
- **Losing the network mid-operation loses no user action:** met in automated tests, for every queued operation, with the request lost before the server and with the answer lost after the server applied it, and for every operation kind across a restart of the app with a non-empty queue: read state, flags, move, delete, permanent delete, send, draft save with attachments, draft discard, folder creation with mail moved into it, rules, automatic replies, signatures, and event and contact card creation, edits and deletion; for IMAP a move whose answer is lost and retried on a new connection, a send whose SMTP answer is lost, and drafts replaced by Message-ID; for POP3 a delete cut off before and after `QUIT`, and an interrupted download. One loss was found and fixed: a folder created on the server whose answer was lost was created again on retry, refused as a duplicate, and undone with the mail moved into it. Unverified: the running desktop app on a network that really drops (the queue's scheduling and push reconnection in the shell), and a restart with a folder creation or a calendar or contact change still queued.

## P2 — Migration and familiar workflows (6 weeks)

Early implementations of some items exist on 2026-11-21, built ahead of the phase; the phase dates are unchanged and the phase is not started. These items are not complete until the phase exit criteria are met. Items without a note below have not been started.

Work:
- PST library spike first, on real-world files including large and legacy ones; answers Q1 (D16). Done 2026-11-21: `outlook-pst` with upstream fixes (D24), tested on real files under D23; ANSI files are still unverified, and no second readable real file is available (D26).
- PST import: choose a file, preview the folder tree, upload to the server, report progress, resume after interruption. Early implementation: mail only, into a new folder, with a per-folder report (calendar items and contacts follow in P3).
- Signatures per identity, with HTML and images. Early implementation: signatures per identity; since 2026-11-22 (p2-sig-01) with font size, colour and pictures sent as inline parts, a separate signature for replies and forwards, and import of an Outlook signature file. See "P2: signatures with HTML and images" in `docs/02-architecture.md`.
- Message templates and quick text (card ux-57, D62): templates (subject, body with pictures, recipients) and quick text (short snippets inserted at the cursor, from a menu, with `Mod+J`, or by a typed trigger), kept on the server in a `Templates` folder and managed in Settings. Started early 2026-11-28; attachments in templates are not built. See "Message templates and quick text" in `docs/02-architecture.md`.
- Rules: a rule editor that stores rules as Sieve on the server. Early implementation: rules stored as a Sieve script over JMAP for Sieve, and for IMAP accounts through ManageSieve on the IMAP host (D71); the app edits the server's active script rule by rule, in step with Roundcube webmail (D72).
- Vacation responses. Early implementation: automatic replies over the JMAP VacationResponse.
- Complete shortcut set of the conventions business users know, drag and drop to folders, context menus. Early implementation: a shortcut table, a message context menu and drag to folders; also favourite folders, search filters with highlighted matches, and a Move to folder dialog with New folder (2026-11-21). The desktop windows behave like application windows: no browser context menu, reload, history, page zoom or page bounce, and a native macOS menu bar (2026-11-22; unverified on Windows).
- Message list and reading pane, as in the agreed mockup (p2-19, p2-24 to p2-28): quick actions on a hovered row and a selection pane for a multiple selection (the last selected message with the others as a stack of cards, ux-50); an Undo notice after a move or delete; an offline notice in the list and Edit or Cancel sending for messages waiting in the Outbox; the narrow-window layouts at 1100 and 860 px; the reading-pane position (right, bottom, off) and "mark as read after n seconds"; sender initials, on by default and switchable off (D28). Early implementation on 2026-11-21, mail only; see "Message list and reading pane" in `docs/06-design-system.md`.
- Composer window and Create rule (p2-21, p2-23), as in the agreed mockup: a New message opens in a window of its own and an inline reply can pop out, with underline, pasted or inserted images as attachments, and a chip per attachment while it is added; "Create rule…" from the selected message and "Run now" on the messages already in a folder, counted first and queued like changes made by hand. Early implementation on 2026-11-21; see "Composer window" and "Create rule from a message" in `docs/06-design-system.md`. Images are not placed in the body and the upload to the server shows no byte progress (both explained there).
- Account autoconfiguration: the user enters only an address and a password. Early implementation: the JMAP server is found from the email address; IMAP and SMTP from SRV records; IMAP or POP3 and SMTP from the domain's autoconfig file, then that of its MX host's domain, over HTTPS only; when nothing is found, the manual form opens with guessed host names marked as guesses (p2-auto-01, 2026-11-22). A central provider database is not used (open question). See "IMAP, POP3 and SMTP settings from autoconfig" in `docs/02-architecture.md`.
- Signed and notarized macOS installer, automatic updates, beta and stable channels. Early implementation on 2026-11-21 (p2-06): the updater in Settings > About. Since 2026-11-25 (rel-01, D54): releases are GitHub Releases built by a workflow on a tag, with a universal macOS build that is signed, notarized and stapled, unsigned preview builds for Windows and Linux, and updates from the latest published release; first public release 0.1.1. Only the stable channel is offered (a beta channel needs a place that names the latest pre-release). A clean-machine Gatekeeper check waits for the first notarized build. See "Releases and automatic updates" in `docs/02-architecture.md`.
- A third-party notices file shipped with every release, with licence texts and source links for all dependencies, including the MPL-2.0 ones (D19).
- Obtain a Windows code-signing certificate before P3 starts.
- Logging and an exportable diagnostic report. Early implementation: a rotating log and an exportable problem report.

Exit criteria:
- One real PST file and the public sample files used in the PST library spike import correctly, verified by per-folder message counts; a second real file, ideally ANSI, is verified when one becomes available (D26).
- Installation on a clean macOS machine is not blocked by Gatekeeper.
- A maintainer uses the signed macOS build daily, including PST import.

## P3 — Calendar, contacts and Windows (8 weeks)

Work:
- Windows build first: signed installer, WebView2, the familiar shortcut set; pilot users on Windows start as soon as it is usable. Since 0.1.1 (D54) every release carries an unsigned Windows preview build compiled on CI; nobody has run it yet.
- Contacts: sync, address books, contact groups, autocomplete in the composer, create a contact from a message. Started 2026-11-21 (D27, D29): sync, address books, groups and the search behind autocomplete in the core and store. The desktop app has the Contacts module (address books, contact list with search and A to Z index, detail, create, edit, delete, groups), a contact card from a message sender, and recipient chips with autocomplete in the composer (2026-11-21). Built 2026-11-22 (card p4-12): "Recent mail" and "Upcoming events" in the contact detail, from the local store by the card's addresses, and sorting by first or last name as a setting, with the A to Z index following it; see [P3: contact detail and calendar settings](02-architecture.md#p3-contact-detail-and-calendar-settings). Import from vCard and CSV was built by card p4-04 (see the import item below). Not built: "Schedule a meeting" from a contact.
- Calendar: day, week and month views; create, edit and delete events; recurrence; time zones; reminders. Started 2026-11-21 (D27, D29): sync, create, edit and delete through the queue, recurrence expansion and time zones in the core and store; on macOS the day, work week, week and month views, the event editor with recurrence scope choices, and reminders stored on the server. Reminders window with Dismiss and Snooze, and snooze choices on system notifications (checked in tests; notification delivery not observed), calendar colours chosen from eight swatches or freely and stored on the server, week numbers and shading of hours outside stored work hours (2026-11-21); the Settings controls for work days, work hours and week numbers were built 2026-11-22 (card p4-12), in the desktop Settings window and the web client's dialog. The first day of the week is not a setting yet. Since 2026-11-22 (card p4-10) the desktop app's push stream also carries calendar and contact changes, so changes from another client appear within seconds.
- Meeting invitations: display in the reading pane, accept, decline, tentatively accept, propose; send and update invitations. Started 2026-11-21: display, and accept, tentative and decline saved to the calendar. Built 2026-11-22: sending invitations, updates and cancellations from the event editor (server scheduling), the reply to the organizer and proposing a new time (iMIP through the mail queue); round trips with Outlook and Google Calendar are not yet tested.
- Free/busy lookup where the server supports it. Built 2026-11-22: the scheduling assistant in the event editor, with a "not available from this server" state.
- Import calendars and contacts from PST data files (Outlook), `.ics`, `.vcf` and CSV files. Built 2026-11-21 (card p4-04): calendar and contact folders in the PST import job, and a file import for the three formats in Settings; see [P3: importing calendars and contacts](02-architecture.md#p3-importing-calendars-and-contacts). Checked against a test JMAP server on 2026-11-22 (`dev_server_import_files`: `.ics`, `.vcf` and CSV imported and read back after a sync, no duplicates on a second import); the PST calendar and contact folders are not covered by that test.
- Calendar subscriptions: a read-only calendar from a published iCalendar address (`webcal:` or `https:`), refreshed in the background, as an account without mail (D59, early under D27, card l-01); see [Calendar subscriptions](02-architecture.md#calendar-subscriptions-card-l-01-d59). Built 2026-11-28 in the desktop app (`crates/backend-ics`); verified by tests with synthetic files only, not against real feeds or in the real webview.
- Module switcher and shared search across mail, calendar and contacts. Started 2026-11-21: the module rail and Ctrl+1/2/3 (D28); the title bar's search field finds mail, events and contacts in every module, on desktop and web (2026-11-21).

Exit criteria:
- Installation on a clean Windows machine is not blocked by SmartScreen.
- Two or three pilot users are using NoMailer daily on Windows.
- A pilot user who depends on their current calendar client switches completely.
- Invitations round-trip correctly with Outlook and Google Calendar.
- Recurring events across a daylight-saving change display at the right local time.

## P4 — Web client → 1.0 (4 weeks)

Work:
- Package the core as WebAssembly; implement the web bridge.
- In-memory store; search delegated to the server.
- OAuth sign-in. First complete the browser code flow end to end against the reference server (D17). Started 2026-11-21: the code flow, token handling and Bearer connection work end to end against the pre-production server. Since 2026-11-22 (p4-09): refresh with rotation, renewal before expiry, a token the server refuses renewed with the connection retried once, a refused refresh token leading to the sign-in banner, and sign-out with revocation, checked in a browser against that server. Not checked: Safari and Firefox, a denied consent and a production origin (see [Architecture: P4 web sign-in](02-architecture.md#p4-web-sign-in-calendar-and-contacts-shared-search)).
- Adapt the UI to the browser: compose as an overlay rather than a window.
- Mail, calendar and contacts all available on the web. Started 2026-11-21: Calendar and Contacts run in the browser on the core's own sync and queue. Since 2026-11-22: invitations, replies, proposals and free/busy, reminders while a tab is open, search filters, creating folders and saving attachments; since card p4-08, the Settings dialog, automatic replies, rules with "Run now", the problem report as a download, and "Sign in again" for OAuth accounts (see [Architecture: web parity](02-architecture.md#p4-web-parity-scheduling-reminders-and-small-gaps) and [the Settings dialog](02-architecture.md#p4-web-parity-settings-automatic-replies-rules-and-the-problem-report)).
- Push in the web client. Built 2026-11-22 (card p4-11): the event stream read with `fetch` and a streaming body reader (a browser's `EventSource` cannot send the Bearer token), on the desktop's parsers and scheduler, for mail, calendars and contacts, with the 5-minute sync as fallback and fewer syncs while the tab is hidden; the server's stream checked from a script against the pre-production server (see [Architecture: P4 push in the web client](02-architecture.md#p4-push-in-the-web-client)). Not checked: Safari and Firefox.
- Deployment guide for hosting the web client alongside a JMAP server. Written 2026-11-22 as [Deploying the web client](07-deploying-the-web-client.md); not yet tried on a production deployment.
- Business essentials for 1.0 (D40), on desktop and web, each shown as unavailable when the server lacks the capability: send later; delivery and read receipts; the mailbox quota; shared mailboxes, shared calendars and address books, sending as or on behalf of another address, and delegation. Built 2026-11-22 (cards p4-13 and p4-15): send later (a Send menu with presets and a date and time, held by the server with `FUTURERELEASE` when it offers it, otherwise kept in the local queue until the time; a Scheduled list with Edit and Cancel send), undo send (a delay of 5, 10 or 30 seconds in Settings, default off) and the mailbox quota (a meter in the folder pane and in Settings, Accounts, a warning from 90 percent), in the core, so desktop and web alike; see [Architecture: send later, undo send and the mailbox quota](02-architecture.md#send-later-undo-send-and-the-mailbox-quota-cards-p4-13-and-p4-15-d40). Built 2026-11-22 (card p4-14): delivery and read receipts (an Options area in the composer, a bar in the reading pane to send or refuse a read receipt, with "Always ask", "Never send" and "Always send" in Settings, and a summary of received delivery and read reports), checked against the pre-production server between two test accounts (`dev_server_receipts`); see [Architecture: receipts, categories and follow-up flags](02-architecture.md#receipts-categories-and-follow-up-flags-cards-p4-14-and-p4-23-d40-d43). Built 2026-11-22 (cards p4-16 and p4-17): shared mailboxes, calendars and address books (another user's shared account appears as a linked account with its own folder tree, synced through the existing engine, its rights respected), sharing a folder, calendar or address book with a person from the server's directory at Outlook's Reviewer, Editor or Owner level through the queue, sending as an address the server allows and on behalf of the owner of a shared mailbox, and calendar delegation (events in a calendar shared with write rights); checked against the pre-production server with two test accounts, except sending on behalf to another person, since that server did not deliver mail between the two accounts (see [Architecture: shared mailboxes, calendars and address books, delegation](02-architecture.md#shared-mailboxes-calendars-and-address-books-delegation-cards-p4-16-and-p4-17-d40)).
- Business gaps found by the review of 2026-11-22 (D40), grouped as they will be built:
  - Mail rendering fidelity: pictures embedded in received mail (`cid:`) shown in the body; pictures placed in the composer body; `<style>` blocks kept through a CSS sanitizer; font, size, colour, highlight, alignment, indent and tables in the composer. Built 2026-11-22 (card p4-18, D41; see "P4: mail rendering fidelity" in the architecture document). Checked 2026-11-23 in the desktop app's own webview under its policy (card qa-1.0): the `<style>` blocks were refused there until D48 widened the policy; `cid:` pictures were shown before and after.
  - Folder and list housekeeping: rename, move and delete folders; mark a folder as read; empty Deleted Items and Junk; Junk and Not junk, blocked senders; replied and forwarded state; sorting the message list; saved searches; To, Subject and Flagged search filters. Built 2026-11-22 (card p4-19) on desktop and web, checked against the pre-production server for JMAP; IMAP and POP3 against transcripts only (see [Architecture: P4 folder and list housekeeping](02-architecture.md#p4-folder-and-list-housekeeping)).
  - Files in and out: printing mail and calendars; save and open `.eml`; dragging attachments out; the server's attachment size limit; exporting contacts, calendars and mail; a message in its own window. Built 2026-11-22 (card p4-20, D42; see [Architecture: P4 files in and out](02-architecture.md#p4-files-in-and-out-card-p4-20-d42)): printing a message and the calendar's day, week and month; Save as, open (menu, Cmd+O, drop) and import of `.eml`; the attachment limit from the server; `.vcf`, `.ics` and `.mbox` exports; the message window on desktop. Checked: the core, the shell's file handling and the web build in tests, the UI in WebKit against the stub bridge, and the import and the mbox export against the pre-production server (`dev_server_files`). Not checked: the printed output (pagination, margins) on paper or PDF, the native drag sessions, the file dialogs, the menu's Open and Print in the desktop app, Safari and Firefox. Not built: a duplicate check before importing a file (the pre-production server keeps a second copy), reading the SMTP `SIZE` when an IMAP or POP3 account is added, importing a file into an IMAP or POP3 account, and printing the agenda list.
  - Directory, rooms and event fields: the organization's address list and distribution lists, room and resource booking (both need the server's principals or a shared address book), and Show as and Private in the event editor. Built 2026-11-23 (card p4-21, D44; see [Architecture: directory, rooms and event fields](02-architecture.md#directory-rooms-and-event-fields-card-p4-21-d40-d44)) on desktop and web: the server's directory cached in the store for autocomplete and a read-only Directory view in Contacts, distribution lists as single recipients, Add room in the event editor with the room's answer and free/busy, Show as (Free, Tentative, Busy) and Private, and private events masked in shared calendars. Checked against the pre-production server (`dev_server_directory`, no mail sent): the directory listing, a search for the second test account, booking the test room address, its free/busy, Show as and Private. Not checked there: rooms of type `location` and distribution lists, since that server lists only `individual` principals (the test room is one); a room's own answer.
  - Smaller items: text zoom, contact photos, attachments on events, first day of the week, forward as attachment, a missing-attachment warning, muting a conversation, attachment preview, spell-check language, keyboard and screen-reader checks. Built 2026-11-23 (card p4-22, D46, D47; see [Architecture: smaller items](02-architecture.md#smaller-items-card-p4-22-d40-d46-d47)) on desktop and web: text zoom of the reading pane and composer (Cmd/Ctrl +, − and 0, remembered), contact photos (JSContact `media`, cached after each sync, in the contact detail, the reading pane and list avatars, set and removed in the form), attachments on events (uploaded by the queue as blobs and written as `links`, opened, saved, previewed and removed), the first day of the week, forward as attachment (`message/rfc822`), the missing-attachment question in English and Vietnamese, muted conversations (`$muted`, new messages filed in Archive, D46), attachment preview of pictures, PDF (PDF.js, D47) and text, the spell-check language, and an accessibility check of the main screens in WebKit. Checked against the pre-production server (`dev_server_pim_blobs`, no mail sent): a photo and an event attachment round-trip and are removed. Checked 2026-11-23 (card qa-1.0): text zoom, the attachment preview with PDF.js in its worker, and the other flows in the desktop app's own webview under its policy (text zoom needed D48); the end-to-end suite in Playwright's Firefox passes except for focus differences (Tab stops on scrolling containers, F6 and the mini month's return focus), pasting pictures through a synthetic clipboard event, and dragging UI images, which Firefox allows. Not checked: a forward as attachment sent to a live server, Safari itself, and a screen reader itself.
  - Categories (coloured tags) on mail and events, and follow-up flags with a due date and a reminder; how each is stored is designed with the card (decided 2026-11-22). Built 2026-11-22 (card p4-23, D43; see [Architecture: receipts, categories and follow-up flags](02-architecture.md#receipts-categories-and-follow-up-flags-cards-p4-14-and-p4-23-d40-d43)): categories and follow-up dates kept as keywords on the message, a master list of categories per account on each device, category dots and chips, a Category search filter, categories on events, and follow-up reminders beside event reminders; a category and a follow-up date round-trip through the pre-production server (`dev_server_receipts`). Not checked: how Thunderbird and Outlook show the keywords over IMAP.
  - Decided 2026-11-22 to stay after 1.0: translating the interface (an i18n layer), and S/MIME. Added 2026-11-23 (D48): serving message documents from an origin of their own, so the main window's content security policy can drop `style-src-elem 'unsafe-inline'` and `https:` images.
- Mail sync coverage (card ux-32, D49), on desktop for JMAP and IMAP accounts: every folder's message list complete through a background header backfill, message contents downloaded within a per-account window and storage limit, the search coverage stated; the web client fills the open folder as the user scrolls. Designed 2026-11-23, in five slices. Slice 1 built 2026-11-23 (card ux-33): JMAP folders on desktop are filled to the end in the background with a progress row at the end of the list, and sync reports count only stored rows as removed. Slice 2 built 2026-11-23 (card ux-34): IMAP folders on desktop are filled the same way and lose Load older, and complete folders of both protocols are checked against the server's counts after a sync and repaired when they differ. Slice 5 built 2026-11-23 (card ux-37): the web client lists the open folder one page at a time as the list is scrolled, without a background download. Slice 3 built 2026-11-28 (card ux-35): on desktop, message contents of the last three months (every folder but Junk and Deleted Items, messages up to 5 MB) are downloaded in the background within a 2 GB limit per account, older bodies are evicted first, and the background pauses on Low Power Mode and metered networks on macOS and slows down on battery; the settings and notices of slice 4 followed. Slice 4 built 2026-11-30 (card ux-36): on desktop, Settings, Accounts has an Offline mail group per account (the period of contents to download, the storage limit with its use, the state of the background download), the status bar shows the progress of message lists still downloading, search results state what was searched, and the reading pane says when a message is not downloaded and the server is out of reach. See [Architecture: mail sync coverage](02-architecture.md#mail-sync-coverage-card-ux-32-d49).
- Multiple accounts in one window (card ux-38, D50): every account in one folder pane with collapsible sections in the user's order and colour, Favourites across accounts, unified views, search across accounts, and Calendar and Contacts always on the rail with every account's calendars and address books. Designed 2026-11-23; slice 1 built 2026-11-23, slices 2, 3 and 4 built 2026-11-24, slice 5 built 2026-11-28, slice 6 built 2026-11-30. Slices 1 to 4 before 1.0; 5 to 7 if time allows (see [Architecture: multiple accounts in one window](02-architecture.md#multiple-accounts-in-one-window-card-ux-38-d50)):
  1. The rail always shows Mail, Calendar and Contacts, the Mail badge counts every Inbox, the rail shows one shortcut icon per own account (initials on the account colour, its Inbox unread count, a context menu, drag to reorder), and Calendar shows every account's calendars grouped by account, with an empty state when none has any. Built 2026-11-23, with the stored account order; the colour is not stored yet.
  2. The folder pane shows every account at once, each section collapsible and remembered; the window acts on the selected folder instead of a selected account; the Outbox and failed changes list every account. Built 2026-11-24; Favourites and Search folders followed the selected folder's account until slice 5.
  3. Account colour, stored per device and set from the header's menu and in Settings, Accounts, and reordering from the header (drag, Move up and Move down) and in Settings, Accounts (drag, Alt+Up and Alt+Down on the handle, Move up and Move down in the row's More actions menu, which card ux-65 removed); the order itself is stored since slice 1. Built 2026-11-24 (colour stored since schema version 21; both are local preferences of the device).
  4. Unified views (All Inboxes, Unread, Flagged) with a cross-account store query, account marks on rows and the rules for actions across accounts. Built 2026-11-24 on desktop, without a new index, checked with `perf_50k` over three accounts; "Include in All Inboxes" per account needs a schema change left for later, and the web client has none (D49).
  5. Favourites and Search folders across accounts: one device-wide Favourites list of folders (and pinned unified views) of any account, Search folders listing every account's saved searches, each row marked with its account, and both narrowed to the filtered account and its linked accounts under the rail filter (D56). Built 2026-11-28; saved searches are still stored per account.
  6. Search scope: current folder, this account or all accounts, results from several accounts in one list with each row's account (D68). Built 2026-11-30 on desktop; the web client offers Current folder and This account only.
  7. Many accounts: Show in folder pane per account, Collapse all, and Go to folder across accounts.
- Changing an account's settings in place (card ux-41, D51), on desktop: change the servers, ports, security, user name and sending address of an account without removing it, repair them from discovery, keep the account through a move of its mailbox to another server, and change its protocol, with mail held only on this computer kept as local folders. Designed 2026-11-24 (see [Architecture: changing an account's settings](02-architecture.md#changing-an-accounts-settings-card-ux-41-d51)); slices 1 to 5 built (2026-11-28), slice 6 not. Slices 1 to 5 before 1.0, 6 if time allows; S, M and L are relative sizes:
  1. Change account settings for the same mailbox (M): the manual form prefilled, Test (sign-in and the same-mailbox check), Save only after a pass, the password swapped through a staging item, "Check server settings…" from the sign-in banner. Built 2026-11-24 on desktop, with "Check server settings…" also from a network error in the status bar.
  2. Repair (S): discovery from the account's address compared with the current settings, and the current settings tested.
  3. Rebuild a moved mailbox (L): the confirmation, pending changes kept, re-applied by `Message-ID` or reported as not made, the account's server data downloaded again, signatures and drafts kept. Built 2026-11-28 on desktop; the account card shows the held changes and the local mail instead of a step list.
  4. Change the protocol (L): IMAP or POP3 to JMAP, POP3 to IMAP, JMAP to IMAP; POP3 mail kept as local folders "On this computer"; copies also on the server counted and removable. Built 2026-11-28 on desktop, with the POP3 choice between new mail and everything for a POP3 account on another POP3 server.
  5. Upload local mail to the server (M): an upload job on the PST import job (D30), from "Upload to server…" or a drag onto a server folder. Built 2026-11-28 on desktop, to JMAP and (through `APPEND`) IMAP servers.
  6. Reuse downloaded message contents during a rebuild (M, if time allows).
- Snooze and pin for mail (card ux-56, D61), on desktop and web: Snooze (Later today, Tomorrow, This weekend, Next week, Choose a date…) moves a message to the Snoozed folder with its wake-up time as a keyword, and a running NoMailer client brings it back to the Inbox unread; Pin keeps a message or conversation first in its folders. Built 2026-11-28 (see [Architecture: snooze and pin](02-architecture.md#snooze-and-pin-card-ux-56-d61)); checked against the pre-production reference server, not against IMAP or POP3 servers.
- Unsubscribe for mailing-list mail (card ux-59, D65), on desktop and web: a quiet Unsubscribe after the sender, confirmed in a dialog, that sends the list's one-click request (desktop only), queues a message to the list, or opens its page; never for junk mail. Built 2026-11-29 (see [Architecture: unsubscribe](02-architecture.md#unsubscribe-card-ux-59-d63)); checked with synthetic messages and a local test server only; DKIM is not verified.
- Copy a folder to another account (card ux-61, D66), on desktop: "Copy to account…" on a folder, or a drag onto another account's folder, copies its mail (optionally with its subfolders) into another of the user's accounts with the import job, keeping read state, flags and dates and skipping messages the target folder already has. Built 2026-11-29 (see [Architecture: copying a folder to another account](02-architecture.md#copying-a-folder-to-another-account-card-ux-61-d66)).
- Message importance (card ux-21, D67), on desktop and web: a red exclamation mark (High) or a down arrow (Low) in the message list and the message header, read from `Importance`, `X-Priority` or `Priority`; the composer's Options set it and keep it on the draft. Built 2026-11-29 (see [Architecture: message importance](02-architecture.md#message-importance-card-ux-21-d67)); sorting and filtering by importance are not built.
- Address book picker (card ux-25, D70), on desktop and web (web: directory only): the composer's To, Cc and Bcc labels open a "Select recipients" dialog, also on Cmd+Shift+B (Ctrl+Shift+B), listing contacts, contact groups and the organization directory, with search, multiple selection and To, Cc and Bcc buttons (see [Architecture: address book picker](02-architecture.md#address-book-picker-card-ux-25-d70)). Built 2026-11-30.
- Sorting conversations (card ux-19, D69), on desktop and web: the sort menu (Date, From, Subject, Size, Flag, either direction) also orders the conversation view and All Inboxes as conversations, by the newest message of each conversation in the folder. Built 2026-11-30 (see [Architecture: sorting conversations](02-architecture.md#sorting-conversations-card-ux-19-d69)).
- One week reserved for defects reported by desktop pilot users.

Exit criteria:
- Every everyday action from the desktop app works on the web, except PST import and offline use.
- Pilot users have replaced their previous webmail with the NoMailer web client.
- 1.0 release notes and user documentation are published.

## P5 — IMAP + SMTP adapter (8 weeks)

Work:
- Connect, authenticate, list folders, detect special-use folders. Built early (D33); tested against recorded transcripts and, since 2026-11-22, against one test mailbox on one server through the opt-in `dev_server_imap` tests; other servers not yet tested.
- Sync: QRESYNC where available, CONDSTORE where available, otherwise a windowed UID scan. Built early (D33); tested against recorded transcripts and, since 2026-11-22, against one test mailbox on one server through the opt-in `dev_server_imap` tests; other servers not yet tested.
- IDLE on the inbox, polling elsewhere. Built early (D33); tested against recorded transcripts and, since 2026-11-22, against one test mailbox on one server through the opt-in `dev_server_imap` tests; other servers not yet tested.
- Send over SMTP, save a copy to Sent. Built early (D33); tested against recorded transcripts and, since 2026-11-22, against one test mailbox on one server through the opt-in `dev_server_imap` tests; other servers not yet tested.
- Local threading. Built early (D33, card p5-07): the REFERENCES algorithm of RFC 5256 (based on Zawinski's threading) over `References` and `In-Reply-To`, with missing parents, subject grouping within 30 days and incremental updates; see "Threading" under P5 in the architecture document.
- Rules on IMAP accounts. Built early (D71, card p5-08): the rules dialog stores its Sieve script through ManageSieve (RFC 5804) on the IMAP host, port 4190, with `STARTTLS` required; tested against recorded transcripts and once against the Dovecot test mailbox through the opt-in `dev_server_imap_sieve` test, including a message filed by a rule; other servers not yet tested. No setting for another ManageSieve host or port.
- CalDAV and CardDAV pairing for IMAP accounts, as accounts without mail linked to the mail account (D59); Google needs OAuth sign-in first.
- Compatibility testing: Dovecot, Gmail (app passwords), Outlook.com, Yahoo and common hosting providers.
- App passwords for Gmail and iCloud Mail. Built early (D78, card p5-12): a sign-in profile matched on the server's host name names the provider, asks for an app password with a link to the provider's help page, removes the spaces pasted with it, and explains a refused one; every server's own words on a refused sign-in are shown. Tested against hand-written transcripts only; no Gmail or iCloud test mailbox exists.
- Gmail labels. Built early (D81, card p5-13): on a server with `X-GM-EXT-1`, All Mail, Trash and Spam are the only folders synced, and every other folder shows the same messages through their labels, so each message is stored and shown once; moving between label folders, Archive and delete change labels or move to Trash. Tested against hand-written transcripts and, through opt-in tests, against a Gmail test mailbox.

Exit criteria:
- A maintainer runs an IMAP mailbox in parallel for two weeks with no sync errors.
- An automated compatibility suite runs against Dovecot and at least one other server. The suite exists (card p5-07, `dev_server_imap_compat`) and passes against a Dovecot test mailbox; no second server is available yet.

## P6 — Basic POP3 (2 weeks)

Download by UIDL, optional leave-on-server, send over SMTP. Flags and folders are local only. This phase is skipped if there is no demand by then.

Started early (D34): the POP3 account in the desktop app (download by UIDL into a local Inbox, leave on server for ever, for a number of days or not at all, sending over the SMTP client of the IMAP account, local folders and flags, a local Sent folder). Tested against a scripted server with synthetic data and, once, against the maintainers' test mailbox. Design: "P6: POP3 account (early, D34)" in `docs/02-architecture.md`.

Rules for POP3 accounts (card p6-02, D73): rules run on this computer while mail is downloaded, edited in the same Rules dialog, stored locally and never synced; the Rules page lists, read-only, the server's webmail filters that move mail out of the Inbox when the server lets the account read them (ManageSieve). Built 2026-11-30; see "Rules for POP3 accounts" in `docs/02-architecture.md`.

Folders created by the user on POP3 accounts (card p6-03, D74): new folders and subfolders kept on this computer only, renamed, moved and deleted as other folders; local rules file into them and follow a rename or move; deleting such mail for good also deletes the copies left on the server. Built 2026-11-30; see "Folders created by the user on POP3 accounts" in `docs/02-architecture.md`.

## P7 — Mobile (about 16 weeks)

The choice of mobile shell (Tauri mobile, or Flutter on the same Rust core) is deferred until this phase and will be based on the state of Tauri mobile at that time. A push relay to APNs and FCM is required.

## Contingency

- Each phase includes roughly 15% for defects and unplanned work.
- If the schedule slips, features are cut in this order: POP3 → Linux packages → vacation responses → conversation view in the MVP → free/busy lookup → offline support on the web.
- Never cut: PST import, the familiar shortcut set, code signing, meeting invitations.
