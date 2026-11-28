# Agent guide

Instructions for AI coding agents working in this repository. Human contributors should read [CONTRIBUTING.md](CONTRIBUTING.md); the rules here are consistent with it.

## Project

nomailer is an open-source (Apache-2.0), cross-platform client for mail, calendar and contacts. It is JMAP-first, with IMAP and POP3 planned, and is designed to feel familiar to people coming from Outlook.

**Current stage: mail MVP (slices 1 to 3, decision D22) and most P1 items are built on macOS, with early implementations of several P2 items.** The slices and the status of each P1 and P2 item are in `docs/03-roadmap.md`; "the current roadmap phase" below means the work listed there as current. The repository contains the design documents, the core (data model, sync engine, message rendering, composing, the operation queue, conversations, rules, signatures, automatic replies and mail import jobs), the JMAP backend, the SQLite store, the in-memory store, the web shell (the core in the browser, started early under D27: read, search and change mail, compose, reply, forward and send, and the Settings pages it can back, automatic replies, rules and the problem report among them), the IMAP + SMTP adapter (read-write, started early under D33), the POP3 + SMTP adapter (started early under D34), the PST reader and converter, the Tauri desktop shell and the Svelte UI, laid out as agreed in D28 (module rail, command bar, status bar, Settings in a window of their own). The desktop app can add a JMAP account (finding the server from an email address) or an IMAP account with an SMTP server (found through SRV records or an autoconfig file, or entered by hand) or a POP3 account with an SMTP server (found through an autoconfig file, or entered by hand), read, compose and send mail, file, flag, move, delete and search it, list All Inboxes, Unread and Flagged across the user's own accounts (D50, slice 4), lists Favourites and Search folders of every account in one pane, narrowed to the filtered account by the rail (D56, slice 5), fills every folder's message list in the background for JMAP and IMAP accounts and repairs a complete folder whose count differs from the server's (D49, slices 1 and 2), downloads the contents of recent messages in the background within a per-account window and storage limit, evicting older bodies first, and pauses that work on Low Power Mode and metered networks on macOS (D49, slice 3), keeps working offline through the operation queue, sends later (held by the server when it offers `FUTURERELEASE`, otherwise by the app) with an optional undo-send delay, shows the mailbox quota, shows mailboxes, calendars and address books other users share (as linked accounts), changes an account's server settings in place when they reach the same mailbox (card ux-41, D51, slice 1: tested before saving, the password swapped through a staging item of the secret store) and compares them with the settings its address publishes (Repair, slice 2), shares the user's own with people from the server's directory, offers the organization's directory (people and distribution lists in autocomplete and a read-only Directory in Contacts, rooms and resources in the event editor), sends on behalf of a shared mailbox's owner, requests and answers delivery and read receipts, tags mail and events with categories, keeps message templates and quick text on the server (a `Templates` folder; D62) and inserts them in the composer, sets follow-up flags with a due date and a reminder, snoozes and pins mail (card ux-56, D61), keeps message templates and quick text on the server (card ux-57, D62), mutes conversations, forwards a message as an attachment, warns about a missing attachment, previews attachments (pictures, PDF and text), zooms the text of messages, shows and sets contact photos, attaches files to events, and imports mail from Outlook PST files, prints a message or a calendar view, saves and opens `.eml` files, exports contacts, calendars and mail folders, and opens a message in a window of its own. The calendar and contacts core (P3, started early under D27) syncs calendars, events, address books and contact cards over JMAP into the store, expands recurrences in the core and queues changes; the desktop app has a Calendar module (views, event editor, recurring-event scopes, attendees with a scheduling assistant), sends invitations, updates and cancellations through the server, and shows meeting invitations in the reading pane with replies and proposals sent as iMIP through the mail queue; read-only calendar subscriptions to published iCalendar addresses are accounts without mail (card l-01, D59; desktop only, the address kept in the OS secret store); contacts have a module of their own with recipient autocomplete in the composer. The first public release was 0.1.1 and the latest is 0.1.3 (D54): GitHub Releases built by `.github/workflows/release.yml`, with macOS signed and notarized and Windows and Linux as untested previews. CI is the local script `scripts/ci.sh` before every commit (D18), mirrored by the GitHub workflows from publication. When a command below changes, update this file in the same change.

## Commands

Run from the repository root. Requirements: the stable Rust toolchain with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` requests both), Node.js with npm, `cargo-deny` for the licence check (install: `cargo install cargo-deny --version 0.21.0 --locked`), and on macOS the Xcode command line tools.

| Task | Command |
|---|---|
| All checks below, in order (local CI, D18; mirrored by `.github/workflows/ci.yml`, which adds Linux and Windows builds, D54) | `scripts/ci.sh` |
| Same, without the desktop shell build | `scripts/ci.sh --fast` |
| Format check (workspace members; the vendored crates keep their upstream formatting) | `cargo fmt --check` |
| Lints, native | `cargo clippy --workspace --all-targets -- -D warnings` |
| Lints, `wasm32` | `cargo clippy -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-store-mem -p nomailer-wasm --target wasm32-unknown-unknown -- -D warnings` |
| Build, native | `cargo build --workspace` |
| Check, `wasm32` | `cargo check -p nomailer-core -p nomailer-backend-jmap -p nomailer-backend-ics -p nomailer-store-mem -p nomailer-wasm --target wasm32-unknown-unknown` |
| Tests | `cargo test --workspace` |
| End-to-end tests against a JMAP test server (opt-in; credentials only in the environment; they send mail to the test account itself, and the calendar tests create and delete synthetic events and a contact card) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server` |
| Problem report against a JMAP test server; fails if the report or log holds the account, server or password (opt-in; same variables as above, `NOMAILER_DEV_REPORT_OUT=<file>` keeps the report) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_report` |
| Send later against a JMAP test server that advertises `FUTURERELEASE` (skips otherwise): two messages to the test account itself are sent with a release time about 100 seconds ahead; neither reaches the Inbox before then, the first arrives after it, the second is cancelled (back in Drafts) and never arrives; takes about two and a half minutes; deletes its messages and submissions (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_send_later` |
| Mailbox quota against a JMAP test server: reads the quota, stores it, checks the stored value is the one read; prints the percent only, and says so when the server reports none (opt-in; same variables as above; sends no mail) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_quota` |
| Receipts, categories and follow-up flags against two test accounts on a JMAP test server: a tagged message from the first account to the second asks for a read receipt (and a delivery receipt when the server offers DSN); the second answers it through the queue (`$mdnsent` checked on the server, the copy in Sent); the first receives the read receipt (and the delivery report) and reads it; a category and a follow-up date with a reminder set through the queue are read back by a fresh store; prints booleans, counts and timings only; deletes what it created on both accounts (opt-in; the first account in the variables above, the second in `NOMAILER_DEV_USER2` and `NOMAILER_DEV_PASSWORD2`, skipped without them; mail only between the two accounts) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… NOMAILER_DEV_USER2=… NOMAILER_DEV_PASSWORD2=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_receipts` |
| Calendar colours and reminders against a JMAP test server: creates a tagged calendar, sets its colour through the queue, checks it on the server and after a sync, then finds, snoozes and dismisses the reminder of a tagged event; deletes both (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_calendar_extras` |
| Push for calendars and contacts against a JMAP test server: the shell's push loop holds the stream while another connection creates a tagged event and a tagged contact card over JMAP; each must reach the receiving store through a sync of its kind within 15 seconds; prints timings only; deletes both (opt-in; same variables as above; sends no mail) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_push_pim` |
| Contacts against a JMAP test server: a card from the form, edit, group with a member, suggestions, delete; creates and deletes tagged synthetic cards (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_contacts` |
| Contact photos and event attachments against a JMAP test server: a tagged synthetic card gets a photo from the form, is synced with the photo cached, and loses it again; a tagged synthetic event gets a text file through the queue (uploaded as a blob), a fresh store lists and downloads it, and it is removed; both deleted, also after a failed step; SENDS NO MAIL; prints booleans and counts only (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_pim_blobs` |
| Folders against a JMAP test server: a folder created through the queue, mail moved into it while it is a placeholder, the folder filter of search; creates and deletes a tagged folder and message (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_folders` |
| Folder and list housekeeping against a JMAP test server: a tagged folder with a child renamed, moved, marked read, emptied and deleted into Deleted Items and for good through the queue, each folder write with its answer lost once; two tagged messages sent to the test account itself, one marked Junk and Not junk (prints the keywords the server keeps); a synthetic sender blocked and unblocked through the rules script, which is removed afterwards (skipped while the account has rules of its own); never empties the account's own Deleted Items or Junk; deletes what it created (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_housekeeping` |
| Meeting invitations against a JMAP test server: creates a tagged meeting with a sub-address of the test account as attendee, sends the invitation and an update, looks up free/busy, sends a REPLY and a COUNTER through the mail queue, cancels the meeting, and checks the `METHOD` of every message received; deletes the event and the messages (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_invitations` |
| Directory, rooms, Show as and Private against a JMAP test server: lists the server's directory into the store (prints counts by type), finds the second test account by a directory search and in autocomplete, books a room address with a tagged synthetic event written with `sendSchedulingMessages: false` (prints the room principal's type and the participant's kind and status), reads the room's free/busy, checks Show as and Private on the server, and deletes the event; SENDS NO MAIL (opt-in; same variables as above, `NOMAILER_DEV_USER2` and `NOMAILER_DEV_ROOM` optional, steps skipped without them) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… NOMAILER_DEV_USER2=… NOMAILER_DEV_ROOM=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_directory` |
| Sharing and delegation against a JMAP test server with two test accounts: the first shares a tagged folder and calendar with the second through the queue; the second finds the linked account, reads and marks the tagged message, adds an event to the calendar and sends one tagged message on behalf of the first to its own address (checks From and Sender); the first revokes both shares and the linked account goes away; deletes what it created, also after a failed step (opt-in; `NOMAILER_DEV_URL`, the first account in `NOMAILER_DEV_USER`/`NOMAILER_DEV_PASSWORD`, the second in `NOMAILER_DEV_USER2`/`NOMAILER_DEV_PASSWORD2`; prints no account data) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… NOMAILER_DEV_USER2=… NOMAILER_DEV_PASSWORD2=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_sharing` |
| Header backfill and reconciliation against a JMAP test server, through the shell's own functions: every folder of the test account is listed to the end a page at a time (one page a second, `NOMAILER_DEV_BACKFILL_PACE_MS` to change it) with a sync part way, the stored counts are compared with the server's, then a stored message is forgotten and a message the server never had is added in the local store only and the repair must put both right; prints counts and timings only; temporary database and the `.test` Keychain service; SENDS NO MAIL and writes nothing to the server (opt-in; same variables as above; a few minutes on a mailbox of 50,000 messages) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_backfill` |
| The same against an IMAP test mailbox (the IMAP variables of `dev_server_imap` below; the folder list's totals are not compared, since `STATUS` counts messages marked `\Deleted`) | `NOMAILER_DEV_IMAP_HOST=… … cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_imap_backfill` |
| Body prefetch and the body cache against a JMAP test server (card ux-35, D49), through the shell's own functions: the background work runs to the end with a one-month window (every folder's headers, then the bodies; each body in the window must be stored), then with a 1 MiB limit, which must evict down to it; an evicted message is opened again; prints counts only; temporary database and the `.test` Keychain service; SENDS NO MAIL and writes nothing to the server (opt-in; same variables as above; one step a second, `NOMAILER_DEV_BACKFILL_PACE_MS` to change it) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_prefetch` |
| Remote images against a JMAP test server (card ux-45, D52): synthetic HTML messages with remote images are created with `Email/set` in the test account's Inbox, Junk and Sent (nothing is sent), synced, and rendered through the shell's decision under Ask, a trusted domain and Never load; checks Junk never loads, Sent loads under Ask, `http:` and `//` sources are upgraded to `https:`, and Show images is remembered; prints decisions and counts only; deletes what it created (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_remote_images` |
| Rule "Run now" against a JMAP test server: sends a message to the test account itself, runs a rule on the Inbox that marks it read, flags it and moves it into a new folder through the queue, and checks the server; creates and deletes a tagged folder and message (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_rules_run_now` |
| IMAP and SMTP against a test mailbox: sync, a tagged message sent to the test address itself, flag, move to Trash, delete (and its copy in Sent), IDLE; then the same through the shell's own functions (adding the account, sync, reading, sending and changes through the queue, with a temporary database and the `.test` Keychain service); creates no folders (opt-in; settings only in the environment, never printed; the IMAP port uses implicit TLS, SMTP port 587 or 25 means STARTTLS) | `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_PORT=… NOMAILER_DEV_SMTP_HOST=… NOMAILER_DEV_SMTP_PORT=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_imap` |
| IMAP compatibility suite against any IMAP and SMTP server: prints the capabilities, the code path taken in each area and pass or fail per step (counts and durations only); sends two tagged messages to the test address itself and deletes them and their copies; fails if a step failed (opt-in; same variables as above, `NOMAILER_DEV_COMPAT_LABEL=<name>` names the run, `NOMAILER_DEV_COMPAT_OUT=<file>` keeps the report) | `NOMAILER_DEV_IMAP_HOST=… … cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_imap_compat` |
| IMAP timings against the same test mailbox: prints durations and counts only (connect, first and incremental sync, opening a body, queue runs); sends one tagged message to the test address itself and deletes it and its copy in Sent (opt-in; same variables as above; temporary database and the `.test` Keychain service) | `NOMAILER_DEV_IMAP_HOST=… … cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_imap_bench` |
| POP3 and SMTP against a test mailbox, through the shell's own functions (adding the account, sync, reading, sending with the copy in the local Sent folder, flag, delete to Trash and for good, with messages left on the server and only the tagged message deleted there; temporary database and the `.test` Keychain service; opt-in; settings only in the environment, never printed; reuses the IMAP host, user and password variables, the SMTP port picks the mode as above, and `NOMAILER_DEV_POP_PORT` defaults to 995 with implicit TLS) | `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=… NOMAILER_DEV_SMTP_HOST=… NOMAILER_DEV_SMTP_PORT=… cargo test -p nomailer-desktop -- --ignored dev_server_pop3` |
| Updating a stored password through the shell's own function: JMAP (a stale stored password fails the sync with the kind `auth`, one wrong new password changes nothing, the account's own password is stored and syncs), IMAP + SMTP and POP3 + SMTP (the account's own password again); the password is only ever set to the account's own; temporary database and the `.test` Keychain service (opt-in; JMAP variables as above for `dev_server_password_jmap`, IMAP variables for `dev_server_password_imap` and `dev_server_password_pop3`) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_password` |
| Changing an account's settings in place (card ux-41, slices 1 and 2) through the shell's own functions, after Repair (a sign-in with the current settings and a lookup of the address's published settings, which must change nothing): the JMAP test account changed to an equivalent server address with its own password typed (through the staging item of the `.test` Keychain service) and back, and one wrong typed password refused without a change; the IMAP test mailbox changed to STARTTLS on port 143 and the other SMTP submission port, and back; each checks the same-mailbox verdict, that every stored message keeps its local and server ids and that the next sync stores nothing again; prints verdicts, booleans and counts only; temporary database; removes its Keychain items also after a failed step; SENDS NO MAIL and writes nothing to the server (opt-in; JMAP variables as above for `dev_server_account_settings_jmap`, IMAP variables of `dev_server_imap` below for `dev_server_account_settings_imap`) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_account_settings` |
| Templates and quick text against a JMAP test server (card ux-57, D62): a tagged template with a picture and a recipient saved through the queue into the `Templates` folder; checks that the server holds one copy with the marker keyword, that the mail sync leaves the folder and message out, that a fresh store reads it back intact, that an edit replaces the copy and that a deletion removes it; prints booleans and counts only; SENDS NO MAIL; deletes what it created (the folder stays if the test created it) (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop --bin nomailer-desktop -- --ignored --nocapture dev_server_templates_test` |
| Signatures against a JMAP test server: a signature saved through the queue and read back, a message with it sent to the test account itself; then a signature with pictures, held by the server without them and shown with them after a sync, sent with the picture as an inline `cid:` part (opt-in; same variables as above; run serially because both tests delete the test messages they find; the signature is set back to empty) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --test-threads=1 dev_server_signature` |
| Files in and out against a JMAP test server: three synthetic `.eml` messages imported into a tagged new folder with the server's import, the folder exported as `.mbox` with the shell's writer, read back and compared (count, `Message-ID`s, quoted lines), a cancelled export; prints whether the server keeps a second copy of a repeated import; deletes the folder with its messages (opt-in; same variables as above; sends no mail) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_files` |
| Mail rendering fidelity against a JMAP test server: sends a message with a picture placed in the body and a table to the test account itself, reads it back through `render` and checks that the picture is shown from its `cid:` part and the table survives; deletes the messages (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_rendering_fidelity` |
| Snooze and pin against a JMAP test server (card ux-56, D61), with in-memory stores: a tagged message sent to the test account itself is pinned and snoozed two minutes ahead through the queue (the Snoozed folder is created when the account has none); checks the keywords and the folder on the server, that a second store synced from the server reads the wake-up time, and that waking brings it back to the Inbox unread; prints booleans only; deletes the message, and the Snoozed folder if the test created it (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_snooze_pin` |
| Server discovery against a real domain: JMAP, then the autoconfig lookup (opt-in; sends no password; prints what was tried) | `NOMAILER_DEV_EMAIL=… cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_discovery` |
| PST conversion of every item in a directory of PST files, parsed back; prints counts and error classes only (opt-in) | `NOMAILER_PST_DIR=<dir> cargo test -p nomailer-import-pst -- --ignored --nocapture pst_samples` |
| PST import against a JMAP test server into a new folder that is deleted afterwards; `NOMAILER_DEV_PST_STOP_AFTER=<n>` also stops, resumes and loses one response; `NOMAILER_DEV_PST_MAX_MB=<n>` imports only whole folders that fit in n MB (opt-in; same variables as above) | `NOMAILER_DEV_PST=<file> cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_import_pst` |
| File import of calendars and contacts against a JMAP test server: a synthetic `.ics`, `.vcf` and CSV into a new calendar and address book through the queue, read back after a sync, imported again to check for duplicates; deletes both collections (opt-in; same variables as above) | `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored dev_server_import_files` |
| Performance check on a synthetic 50,000-message mailbox (opt-in, release build, only when asked; temporary database; fails when a step misses its budget; `NOMAILER_PERF_KEEP=<dir>` keeps the mailbox as a data directory for the desktop app) | `cargo test -p nomailer-store-sqlite --release -- --ignored --nocapture perf_50k` |
| Shell checks in a real WKWebView (macOS; hidden windows, never active, nothing shown; part of `cargo test -p nomailer-desktop`; see "Test automation" in `docs/02-architecture.md`) | `cargo test -p nomailer-desktop --test shell` |
| UI checks in a real WKWebView: the UI built with the stub bridge under the app's own content security policy (macOS; hidden windows; part of `cargo test -p nomailer-desktop`; skipped without `ui/dist-e2e`; `NOMAILER_SHELL_UI_NETWORK=1` also requires an `https:` image from the public test service `httpbin.org` to load after Show images) | `npm --prefix ui run build:e2e`, then `cargo test -p nomailer-desktop --test shell_ui` |
| UI end-to-end tests in WebKit (headless, stub bridge, Vite on port 5199, or `NOMAILER_E2E_PORT`; opt-in, after `npm --prefix ui ci` and once `npx --prefix ui playwright install webkit`, a download of about 86 MB) | `scripts/e2e.sh` |
| Root dependencies (the Tauri CLI, `@tauri-apps/cli`; once per checkout) | `npm ci` |
| UI dependencies | `npm --prefix ui ci` |
| UI typecheck | `npm --prefix ui run check` |
| UI unit tests (Node.js test runner, which loads the TypeScript modules through Node type stripping; checked with Node.js 25 only) | `npm --prefix ui test` |
| UI build | `npm --prefix ui run build` |
| Core for the browser: build `nomailer-wasm` for `wasm32` (debug) and generate its glue in `ui/wasm-pkg` (needs `wasm-bindgen-cli` at the version in `Cargo.lock`; not run by CI) | `scripts/build-web.sh` |
| Web build of the UI, after `scripts/build-web.sh`; output in `ui/dist-web` | `npm --prefix ui run build:web` |
| Web client in development, after `scripts/build-web.sh`: proxies the JMAP paths of `NOMAILER_WEB_PROXY` to `http://localhost:5173`; with `NOMAILER_WEB_PROXY_USER` and `NOMAILER_WEB_PROXY_PASSWORD` the proxy signs in itself (test accounts only; values only in the environment) | `NOMAILER_WEB_PROXY=… npm --prefix ui run dev:web` |
| Licences, Rust (policy in `deny.toml`) | `cargo deny --locked check licenses` |
| Licences, npm (policy in the script) | `node scripts/check-npm-licences.mjs` |
| Third-party notices: generate `THIRD-PARTY-NOTICES.txt` for the desktop app (needs `npm --prefix ui ci`; default output `<target dir>/third-party-notices/`; `--check` only verifies that generation succeeds) | `node scripts/third-party-notices.mjs [file]` |
| Desktop app (after the UI build) | `cargo build -p nomailer-desktop --features custom-protocol`, then `<target dir>/debug/nomailer-desktop` |
| Unsigned macOS bundle and disk image in `target/bundle` | `scripts/build-bundle.sh` |
| Set the version everywhere it lives (`package.json`, `ui/package.json`, `Cargo.toml`, their lock files) and print the release steps; refuses a version that is not semantic | `scripts/bump-version.sh X.Y.Z` |
| Release (maintainers only, D54): a pushed tag `vX.Y.Z` runs `.github/workflows/release.yml`, which builds macOS (signed, notarized), Windows and Linux installers and `latest.json` into a draft GitHub Release created beforehand; procedure and secrets in `CONTRIBUTING.md`, "Releasing" | `git tag vX.Y.Z && git push origin vX.Y.Z`, then `gh release create vX.Y.Z --draft --verify-tag` |
| A local release bundle as the workflow makes it, unsigned (release build; only when asked) | `npx tauri build --config apps/desktop/tauri.release.conf.json --no-sign` |
| Desktop app in development, with automatic rebuilds: starts the Vite dev server of `ui/`, builds and runs the shell, rebuilds and restarts it when a Rust file of `apps/desktop` or a workspace crate changes, and hot-reloads Svelte changes. After `npm ci` and `npm --prefix ui ci`; `pnpm tauri dev` works too. Set `NOMAILER_DATA_DIR`; for a stable Keychain signature set `NOMAILER_SIGN_IDENTITY` and use the Cargo runner `scripts/dev-sign-run.sh` (see its header) | `npm run tauri dev` |
| Build the UI and the desktop app, wrap it on macOS in a development bundle (`<target dir>/debug/nomailer.app`, so the Dock shows the app icon), sign it if `NOMAILER_SIGN_IDENTITY` is set, and run it (`--no-run` stops after the build) | `scripts/run-desktop.sh` |

On macOS, set `NOMAILER_SIGN_IDENTITY` to a code-signing identity from `security find-identity -v -p codesigning` (its name or SHA-1 hash) so that every rebuild keeps the same signature and an "Always Allow" given to the Keychain prompt survives rebuilds. The identity is personal; never write it into the repository.

Run the desktop app, and any harness that starts it, with `NOMAILER_DATA_DIR` set to a temporary directory; this keeps the database, settings and Keychain items apart from the real application data (see `CONTRIBUTING.md`). Never write to the real application data directory.

The desktop shell serves the built UI from `ui/dist` only with the `custom-protocol` feature. Without it, it loads the development server at `http://localhost:5173` (`npm --prefix ui run dev`).

### Disk usage

Rust build output grows quickly when several checkouts or git worktrees each keep their own `target/` directory. Agents follow these rules:

1. **Shared build directories.** Every checkout and worktree sets `CARGO_TARGET_DIR` (or `build.target-dir` in a Cargo configuration file outside the repository) to one of a small set of fixed directories, for example `~/.cache/nomailer-target/a` to `~/.cache/nomailer-target/e`: two by default, and one per concurrently active worktree, at most five, while several agents build in parallel, because worktrees that share a directory overwrite each other's build of the workspace's own crates and cause false compile errors. No worktree keeps its own `target/`. The size cap in rule 6 applies to all of them together. Scripts ask Cargo for the target directory instead of assuming `target/`.
2. **No incremental builds for agents.** Build with `CARGO_INCREMENTAL=0` (or `build.incremental = false`). The workspace profile already turns off debug info for dependencies (`[profile.dev.package."*"] debug = false`) and packs debug info (`split-debuginfo = "packed"`).
3. **Release builds only on request.** Build with `--release` only when a task asks for it explicitly, for example a release bundle or the opt-in performance check. Never build in release mode as an intermediate check.
4. **`wasm32` is checked, not built.** Use `cargo check --target wasm32-unknown-unknown`, as `scripts/ci.sh` does.
5. **Remove merged worktrees.** Once a branch is merged, remove its worktree with `git worktree remove`. Do not keep merged worktrees around.
6. **Size cap.** All build directories together stay under 15 GB. Above the cap, run `cargo sweep --time 2` on each build directory; if they are still above it, run `cargo clean` on the least recently used one.
7. **Report.** Whenever space is reclaimed, report the size before and after.

## Where things are

| Path | Contents |
|---|---|
| `crates/core` | Portable core; `src/shell` holds the traits each shell implements; `src/pim` holds calendars and contacts; `src/export.rs` writes `.mbox`, `.vcf` and `.ics` files |
| `crates/backend-jmap` | Thin JMAP layer and the JMAP Mail backend; fixtures recorded from a server with synthetic data |
| `crates/store-sqlite` | The core's `Store` on SQLite, native only |
| `crates/store-mem` | The core's `Store` in memory, for the web shell |
| `crates/store-tests` | Conformance tests shared by both stores; not shipped |
| `crates/import-pst` | PST reading and conversion to RFC 5322 (native only, D24); never a dependency of the core |
| `crates/backend-pop3` | POP3 + SMTP adapter (P6, early under D34): download by UIDL into the local store, leave on server, local folders and flags, sending through the SMTP client of `backend-imap`; native only |
| `crates/backend-ics` | Read-only calendar subscriptions (card l-01, D59): a published iCalendar file fetched through the shell's `HttpClient`, as the one calendar of an account without mail; synthetic fixtures in `fixtures/` |
| `crates/backend-imap` | IMAP + SMTP adapter (P5, early under D33): the IMAP Mail backend with changes, drafts and the copy in Sent, SMTP submission, the inbox watch (IDLE), SRV discovery; native only; transcripts in `fixtures/` |
| `crates/wasm` | The web shell: the core packaged for the browser with `wasm-bindgen`, shell traits on browser APIs |
| `apps/desktop` | Tauri 2 desktop shell; allow-listed commands in `build.rs` and `capabilities/` (one capability per window: `main.json`, `settings.json`, `reminders.json`, `composer.json`) |
| `ui` | Svelte + TypeScript UI; `ui/src/bridge` is the only place that reaches a shell; the build mode picks the desktop or web bridge; `ui/src/settings` is the Settings window |
| `vendor/` | Patched third-party crates (`outlook-pst`, `compressed-rtf`, MIT; D25). Not workspace members; do not edit except as `vendor/outlook-pst/VENDORED.md` allows |
| `spikes/` | Throwaway spike binaries, each with its own Cargo workspace; not built by CI |
| `scripts/ci.sh` | Local CI, run before every commit |
| `.github/workflows/release.yml`, `scripts/bump-version.sh`, `CHANGELOG.md`, `apps/desktop/tauri.release.conf.json`, `apps/desktop/entitlements.plist` | Releases (D54): the release workflow, the version script, the changelog, the bundle overlay that adds the third-party notices, the hardened-runtime entitlements; `apps/desktop/src/updates.rs` is the updater in the shell |
| `scripts/third-party-notices.mjs`, `scripts/licence-texts/` | Generates the third-party notices shipped in the app bundle; standard texts for packages that ship no licence file |
| `apps/desktop/src/eml.rs`, `exports.rs`, `drag_out.rs` | Files in and out (card p4-20): `.eml` files under tokens, exports, native drag sessions with the `drag` crate |
| `deny.toml`, `scripts/check-npm-licences.mjs` | Licence allow-lists for Rust and npm dependencies; a new licence or an MPL-2.0 dependency needs a decision-log entry |
| `.github/workflows` | GitHub Actions mirror of `scripts/ci.sh`; they run once the repository is published |
| `docs/01-vision-and-scope.md` | Goals, audience, scope for 1.0, out-of-scope list |
| `docs/02-architecture.md` | Stack, components, data model, portability constraints, open technical questions |
| `docs/03-roadmap.md` | Phases P0–P7, deliverables, exit criteria |
| `docs/04-moving-from-outlook.md` | Moving to nomailer: adoption paths and PST import requirements |
| `docs/05-risks-and-decisions.md` | Risk register, decision log, open questions |
| `docs/06-design-system.md` | Design tokens, components, density, theming; implemented in `ui/src/app.css` |
| `docs/07-deploying-the-web-client.md` | Hosting the web client beside a JMAP server: one origin, OAuth client registration, headers, updating |

Read the relevant document before changing anything it governs. The documents are the source of truth; code follows them, not the other way round.

## Working rules

### 1. Design before code

- Do not write production code for something the documents do not describe. Update the design first, in the same change or an earlier one.
- Stay inside the current roadmap phase. Work that belongs to a later phase goes to the backlog, not into the change at hand.
- Do exactly what was asked. Do not add features, refactors or files beyond the request; propose them instead.

### 2. Decisions are append-only

- Decisions live in the decision log in `docs/05-risks-and-decisions.md`.
- Never edit or delete an existing entry. To change a decision, add a new entry that names the one it supersedes and gives the reason.
- If a task conflicts with a recorded decision, stop and raise it. Do not work around it silently.

### 3. Be honest about what is verified

- Do not present an assumption as a fact. Mark unverified statements as unverified and add them to "Open technical questions" in the architecture document.
- Do not state library capabilities, licences, RFC numbers or server behaviour from memory in documentation. Check the source, or mark the statement as unverified.
- Report results as they are. If a test fails or a step was skipped, say so.

### 4. Keep documents consistent

- A change to scope, dates, phases or architecture must be applied to every document that mentions it, including the root `README.md`.
- Dates use ISO format (`2027-06-27`) in documents.
- Keep the phase codes (P0–P7), decision ids (D*n*), risk ids (R*n*) and question ids (Q*n*) stable. Do not renumber existing entries without being asked.

### 5. Language and tone

- Everything in the repository is written in English: documents, code comments, identifiers, commit messages, issue and pull-request text.
- Write plainly and professionally. No marketing language, no emoji, no filler.
- Refer to "the maintainers" and "pilot users". Do not name individuals, customers or private infrastructure.

### 6. Public repository hygiene

This repository is public. Never commit:

- Credentials, tokens, private keys, or `.env` files.
- Real email addresses, message content, calendar entries or contact data. Fixtures must be synthetic.
- Customer names, hostnames, internal URLs or operational plans.
- Links to private documents or dashboards.

## Architecture invariants

These come from `docs/02-architecture.md`. Violating one is a design change and needs a decision-log entry.

1. **The UI reads only from the local store.** No network call sits between a user action and the first visible response.
2. **Every write goes through the operation queue.** No direct server mutation from the UI or from command handlers.
3. **The core is portable.** No direct use of threads, the filesystem, the keychain, TCP sockets, wall-clock time or randomness in the core; each is reached through a trait supplied by the shell. The core must build for both a native target and `wasm32`.
4. **The UI never calls Tauri APIs directly.** All calls go through the bridge.
5. **Branch on capabilities, never on protocol names.** No `if jmap` / `if imap` outside backend crates.
6. **Local ids are primary keys.** Server ids are attributes. Never assume a message belongs to exactly one folder.
7. **Untrusted content stays sandboxed.** HTML mail is sanitized in the core and rendered in a sandboxed frame with remote content blocked by default. Invitations and contact cards from email are never applied without user action.
8. **Secrets are persisted only in the OS secret store.** Never in the local database, logs or diagnostic reports. A shell may keep one in process memory for the lifetime of the app run.

## Conventions for code

- **Rust:** stable toolchain, `rustfmt` defaults, `clippy` with warnings denied. No `unwrap` or `expect` outside tests. No `unsafe` without a comment explaining why it is sound.
- **TypeScript:** strict mode. No `any` without a comment explaining why.
- **Tests:** new behaviour needs tests. Protocol code is tested against recorded server responses. A bug fix starts with a failing test.
- **Dependencies:** add one only when it does substantial work. Its licence must be compatible with Apache-2.0 distribution. State the reason in the pull request.
- **Comments:** explain why, not what. No commented-out code.
- **Errors:** user-facing messages say what went wrong and what to do. Never log message bodies, addresses or credentials.

## Git

- Never commit directly to the default branch. Work on a branch named `<type>/<short-description>`, for example `docs/calendar-data-model`.
- Commit messages follow Conventional Commits: `<type>(<scope>): <summary>`, imperative mood, summary under 72 characters. Types: `feat`, `fix`, `docs`, `refactor`, `test`, `build`, `ci`, `chore`.
- One logical change per commit and per pull request.
- Commit or push only when asked. Never force-push a shared branch, rewrite published history, or skip hooks.
- A pull request description states what changed, why, how it was verified, and what was not verified.

## Before finishing a task

- [ ] The change does what was asked and nothing more.
- [ ] Affected documents are updated and consistent with each other.
- [ ] No architecture invariant is violated, or a decision-log entry explains the change.
- [ ] Nothing private or secret is included.
- [ ] Unverified statements are marked.
- [ ] `scripts/ci.sh` passes: formatting, lints and tests for both native and `wasm32` targets.
