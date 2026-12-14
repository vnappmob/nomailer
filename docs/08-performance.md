# Performance

This document keeps NoMailer's performance measurements: what is measured and why, how, the current results, the results of past releases, and what is not measured. The rules for publishing them are decision D106 in the [decision log](05-risks-and-decisions.md#decision-log). The same data is shown on the website's performance page.

The tables between the `perf:` markers below are written by `scripts/perf-record.mjs` from [`performance/results.json`](performance/results.json); do not edit them by hand.

## What is measured, and why

The [vision](01-vision-and-scope.md) sets four targets on a 50,000-message mailbox: launch to a visible message list under 1 s, switching folders under 100 ms, a first local search result under 300 ms, idle memory under 300 MB. Since the UI reads only from the local store (architecture invariant 1), the store and the core decide most of what a user waits for when they open the app, change folder, scroll, sort or search.

The benchmark is `perf_50k` in `crates/store-sqlite/tests/perf_50k.rs`. It generates synthetic mailboxes, never real mail:

- **50,000 messages over five folders**, 30,000 of them in the Inbox, three messages per conversation, two thirds read, 2,000 bodies of about 60 KB of HTML, everything indexed for search;
- the same mailbox with **two more accounts of 25,000 messages** each, for the unified views (All Inboxes, Unread, Flagged) over 100,000 messages;
- **50,000 messages in one folder**, the worst case for a folder's list;
- a **header backfill** of 50,000 message summaries into an empty store, in pages of 500, as the background sync does after an account is added (D49);
- optionally, with `perf_50k_prefetch`, the **body prefetch** of 48,000 messages.

Each step times what the store and the core do for one user action, with the page sizes the UI asks for (200 rows). The steps have budgets: the store's share of the targets, with a margin left for the bridge and the webview (250 ms for launch, 60 ms for a folder switch, a page or opening a message, 150 ms for a search, 100 ms for applying a sync, 1 s for a backfill page). In a release build the test fails when a step misses its budget. The P1 exit criteria in the [roadmap](03-roadmap.md) record the first measurement (2026-11-22); that status is kept as history, and this document carries the later results.

## Method

- **Build:** release (`--release`), the benchmark of the commit being measured.
- **Machine:** one developer Mac, named in each result (processor, memory, macOS version), with the Rust compiler version. Other work on the machine is kept light while measuring, and the load average at the start of each run is recorded, since a shared machine makes single runs vary by about 20 %.
- **Runs:** each result is the median of at least three runs of the whole benchmark; the minimum and maximum are kept.
- **Recording:** `scripts/perf-record.mjs` runs the benchmark, parses the `PERF <label>: <ms> ms (budget <n> ms)` lines it prints and writes the entry for the commit into `docs/performance/results.json`. A step is identified by a stable key made of the benchmark's section and its label; when a label is reworded without a change in what it measures, the script maps the old key to the new one, otherwise the two stay separate.
- **Past releases** are measured from a worktree of their tag with the tag's own benchmark, on the same machine and compiler. A release whose benchmark cannot be built or run is recorded as skipped, with the reason; its old code is not patched.

The times are the store's and the core's work only: a few milliseconds here is what makes a sub-100 ms folder switch possible, not the whole of it.

## How to reproduce

From the repository root, on a machine that is otherwise idle:

```bash
cargo test -p nomailer-store-sqlite --release --test perf_50k -- --ignored --nocapture perf_50k --skip perf_50k_prefetch
```

To record a result (three runs by default; `--prefetch` adds the body prefetch, which takes some minutes a run):

```bash
node scripts/perf-record.mjs --runs 3
```

To measure an older release into this checkout's results:

```bash
git worktree add --detach ../nomailer-v0.1.20 v0.1.20
node scripts/perf-record.mjs --dir ../nomailer-v0.1.20
git worktree remove ../nomailer-v0.1.20
```

`node scripts/perf-record.mjs --update-doc` rewrites the tables of this document from the results file.

## Current results

<!-- perf:current -->
main after 0.1.32 (commit `f101a7f`), measured 2026-12-13 on Apple M4 Pro, 24 GB, macOS 27.3, rustc 1.100.1; median of 3 runs, load average at the start of each run 2.8, 3.4, 3.33.

| Step | Median | Range | Budget |
|---|---|---|---|
| Open the app: folders and the first 200 conversations | 2.1 ms | 2.1 ms to 2.2 ms | 250 ms |
| Switch folder (Inbox, 200 conversations) | 1.2 ms | 1.2 ms to 1.3 ms | 60 ms |
| Switch folder (Archive, 200 conversations) | 1.1 ms | 1.1 ms to 1.2 ms | 60 ms |
| Switch folder (Inbox, 200 messages) | 0.3 ms | 0.3 ms to 0.3 ms | 60 ms |
| Scroll 10 pages of conversations, slowest page | 4.3 ms | 4.3 ms to 4.4 ms | 60 ms |
| Scroll 10 pages of conversations, all pages | 26.9 ms | 26.5 ms to 27.4 ms | none |
| Refresh with 2,000 conversations shown | 9.6 ms | 9.3 ms to 10.1 ms | 120 ms |
| Jump to the oldest page of the Inbox | 8.9 ms | 8 ms to 9.3 ms | 60 ms |
| Sort by subject: conversations at row 2,000 | 11.5 ms | 10 ms to 12.8 ms | 60 ms |
| Sort by sender: messages at row 10,000 | 6.6 ms | 6.1 ms to 6.6 ms | 60 ms |
| Show only unread: first 200 conversations | 1.8 ms | 1.6 ms to 1.9 ms | 100 ms |
| All Inboxes over 3 accounts: conversations at row 2,000 | 33.8 ms | 32.6 ms to 34.1 ms | 60 ms |
| Unread over 3 accounts, by subject | 26.9 ms | 26.6 ms to 27 ms | 60 ms |
| Open a message (60 KB of HTML) | 2.6 ms | 2.5 ms to 2.7 ms | 60 ms |
| Search a common word | 22.9 ms | 21.9 ms to 23.1 ms | 150 ms |
| Search a word prefix | 44.9 ms | 42.5 ms to 46.1 ms | 150 ms |
| Search two words | 9.1 ms | 8.6 ms to 9.3 ms | 150 ms |
| Apply a sync with 500 changes pending | 27.7 ms | 26.8 ms to 30.4 ms | 100 ms |
| Open the app, 50,000 messages in one folder | 2.2 ms | 2 ms to 2.4 ms | 250 ms |
| Scroll, 50,000 in one folder, slowest page | 5 ms | 4.9 ms to 5.2 ms | 60 ms |
| Header backfill, slowest page of 500 | 140.5 ms | 137.7 ms to 166 ms | 1.0 s |
| Header backfill, 50,000 summaries in all | 7.8 s | 7.8 s to 7.9 s | none |
<!-- /perf:current -->

## Across releases

The median of the main steps for each measured release, oldest first. A dash means that release's benchmark did not have the step yet. Releases 0.1.9, 0.1.16, 0.1.28 and 0.1.29 changed neither the store nor the core and were not measured; 0.1.25, 0.1.30 and 0.1.32 changed neither either and were measured as reference points. No release was skipped. 0.1.1 was measured while the machine was busier than for the others (load average 3 to 7 at the start of its runs, against 1 to 4).

What the history shows:

- **0.1.4 made list pages slower.** Opening the app went from 1.7 to 7.3 ms, switching to the Inbox's conversations from 0.9 to 6.4 ms and the slowest page while scrolling from 3.7 to 9.3 ms, all within budget. This is the pinned-mail regression described below; it stayed until the fix after 0.1.32.
- **0.1.13 made the header backfill about four times faster.** The slowest page of 500 summaries went from about 525 to 128 ms, and the whole backfill of 50,000 summaries from 25 to 7 s, when every foreign key of the store got an index (a change made to speed up clearing mail).
- From 0.1.13 to 0.1.32 the steps stay within a few percent of each other, which is about the spread between runs on a shared machine.

<!-- perf:history -->
| Version | Date | Open the app | Switch folder | Scroll, slowest page | Sort by subject | Search a prefix | Apply a sync | Backfill, slowest page |
|---|---|---|---|---|---|---|---|---|
| 0.1.1 | 2026-11-25 | 1.7 ms | 0.9 ms | 3.9 ms | – | 44.2 ms | 26.3 ms | 556.3 ms |
| 0.1.2 | 2026-11-28 | 1.7 ms | 0.9 ms | 3.7 ms | – | 42.1 ms | 24.7 ms | 524.1 ms |
| 0.1.3 | 2026-11-28 | 1.6 ms | 0.9 ms | 3.7 ms | – | 42.2 ms | 24.2 ms | 522.9 ms |
| 0.1.4 | 2026-11-30 | 7.3 ms | 6.4 ms | 9.3 ms | 28.4 ms | 42.4 ms | 26.6 ms | 523.6 ms |
| 0.1.5 | 2026-11-30 | 7.4 ms | 6.4 ms | 9.5 ms | 28.4 ms | 42.4 ms | 26.5 ms | 523.3 ms |
| 0.1.6 | 2026-12-01 | 7.3 ms | 6.5 ms | 9.4 ms | 28.5 ms | 42.5 ms | 26.4 ms | 525.5 ms |
| 0.1.7 | 2026-12-01 | 7.3 ms | 6.4 ms | 9.2 ms | 28.2 ms | 42.5 ms | 26.6 ms | 523.7 ms |
| 0.1.8 | 2026-12-01 | 7.3 ms | 6.5 ms | 9.2 ms | 28.5 ms | 42.3 ms | 26.6 ms | 526.1 ms |
| 0.1.10 | 2026-12-02 | 7.3 ms | 6.4 ms | 9.3 ms | 28.3 ms | 42.9 ms | 26.8 ms | 527 ms |
| 0.1.11 | 2026-12-02 | 7.2 ms | 6.5 ms | 9.1 ms | 28.7 ms | 43.3 ms | 26.8 ms | 528.9 ms |
| 0.1.12 | 2026-12-03 | 7.3 ms | 6.6 ms | 9.7 ms | 28.6 ms | 42.7 ms | 26.6 ms | 525.7 ms |
| 0.1.13 | 2026-12-03 | 7.3 ms | 6.5 ms | 9.3 ms | 28.5 ms | 42.6 ms | 24.7 ms | 127.8 ms |
| 0.1.14 | 2026-12-03 | 7.3 ms | 6.5 ms | 9.3 ms | 28.9 ms | 42.7 ms | 25.3 ms | 128 ms |
| 0.1.15 | 2026-12-04 | 7.2 ms | 6.4 ms | 9.3 ms | 28.5 ms | 42.4 ms | 25 ms | 128.8 ms |
| 0.1.17 | 2026-12-04 | 7.4 ms | 6.5 ms | 9.4 ms | 28.8 ms | 44 ms | 26.3 ms | 134.3 ms |
| 0.1.18 | 2026-12-05 | 7.4 ms | 6.5 ms | 9.4 ms | 28.7 ms | 42.7 ms | 25.2 ms | 130 ms |
| 0.1.19 | 2026-12-05 | 7.5 ms | 6.5 ms | 9.5 ms | 28.7 ms | 42.9 ms | 26.8 ms | 130.3 ms |
| 0.1.20 | 2026-12-05 | 7.6 ms | 6.7 ms | 9.4 ms | 28.6 ms | 43.1 ms | 26.9 ms | 131.6 ms |
| 0.1.21 | 2026-12-05 | 7.5 ms | 6.5 ms | 9.6 ms | 28.5 ms | 42.9 ms | 26.8 ms | 132.3 ms |
| 0.1.22 | 2026-12-06 | 7.5 ms | 6.5 ms | 9.5 ms | 28.9 ms | 42.6 ms | 27 ms | 131.7 ms |
| 0.1.23 | 2026-12-07 | 7.4 ms | 6.5 ms | 9.6 ms | 28.6 ms | 43 ms | 27 ms | 132.1 ms |
| 0.1.24 | 2026-12-07 | 7.4 ms | 6.4 ms | 9.6 ms | 28.4 ms | 43.1 ms | 26.6 ms | 135.6 ms |
| 0.1.25 | 2026-12-07 | 7.5 ms | 6.6 ms | 9.5 ms | 28.7 ms | 43.2 ms | 27.1 ms | 132.1 ms |
| 0.1.26 | 2026-12-08 | 7.6 ms | 6.6 ms | 9.5 ms | 28.7 ms | 43.1 ms | 26.9 ms | 133.7 ms |
| 0.1.27 | 2026-12-08 | 7.5 ms | 6.6 ms | 9.5 ms | 28.6 ms | 43.3 ms | 26.9 ms | 132.9 ms |
| 0.1.30 | 2026-12-11 | 7.5 ms | 6.6 ms | 9.5 ms | 28.6 ms | 43.2 ms | 26.9 ms | 140.2 ms |
| 0.1.31 | 2026-12-11 | 7.8 ms | 6.7 ms | 9.8 ms | 29.5 ms | 45.1 ms | 28.5 ms | 137.6 ms |
| 0.1.32 | 2026-12-12 | 7.6 ms | 6.6 ms | 10.3 ms | 30.3 ms | 44.6 ms | 27.7 ms | 138.1 ms |
| main after 0.1.32 | 2026-12-12 | 2.1 ms | 1.2 ms | 4.3 ms | 11.5 ms | 44.9 ms | 27.7 ms | 140.5 ms |
<!-- /perf:history -->

## A regression and its fix: pinned mail (card perf-01)

Pinning (card ux-56, 2026-11-28) puts pinned messages and conversations at the top of every folder page. To find them, each page first read the folder's pinned rows; in every order except by date the database walked the whole folder's sort index to do so, and the pinned conversations were looked up once per message of the folder. Every page, in every order, paid 5 to 25 ms more, and nothing missed its budget, so the benchmark still passed and the regression went unnoticed for two weeks. Card perf-01 (2026-12-12) found it by comparing with the November numbers and made the pinned part read only the pinned rows (`email_mailboxes_pinned`, and the pinned threads' messages for conversations); a store test now counts the database steps of both queries, so the walk cannot come back unseen. Rows and order did not change.

Before is the last release with the regression, after is the first commit with the fix:

<!-- perf:perf01 -->
| Step | 0.1.32 | main after 0.1.32 | Change |
|---|---|---|---|
| Open the app: folders and the first 200 conversations | 7.6 ms | 2.1 ms | -72 % |
| Switch folder (Inbox, 200 conversations) | 6.6 ms | 1.2 ms | -82 % |
| Switch folder (Archive, 200 conversations) | 3.2 ms | 1.1 ms | -66 % |
| Switch folder (Inbox, 200 messages) | 0.3 ms | 0.3 ms | 0 % |
| Scroll 10 pages of conversations, slowest page | 10.3 ms | 4.3 ms | -58 % |
| Scroll 10 pages of conversations, all pages | 83 ms | 26.9 ms | -68 % |
| Refresh with 2,000 conversations shown | 15.5 ms | 9.6 ms | -38 % |
| Jump to the oldest page of the Inbox | 8.6 ms | 8.9 ms | +3 % |
| Sort by subject: conversations at row 2,000 | 30.3 ms | 11.5 ms | -62 % |
| Sort by sender: messages at row 10,000 | 12.1 ms | 6.6 ms | -45 % |
| Show only unread: first 200 conversations | 23.1 ms | 1.8 ms | -92 % |
| All Inboxes over 3 accounts: conversations at row 2,000 | 45.3 ms | 33.8 ms | -25 % |
| Unread over 3 accounts, by subject | 26.6 ms | 26.9 ms | +1 % |
| Open a message (60 KB of HTML) | 2.7 ms | 2.6 ms | -4 % |
| Search a common word | 22.5 ms | 22.9 ms | +2 % |
| Search a word prefix | 44.6 ms | 44.9 ms | +1 % |
| Search two words | 9.1 ms | 9.1 ms | 0 % |
| Apply a sync with 500 changes pending | 27.7 ms | 27.7 ms | 0 % |
| Open the app, 50,000 messages in one folder | 11.8 ms | 2.2 ms | -81 % |
| Scroll, 50,000 in one folder, slowest page | 14.3 ms | 5 ms | -65 % |
| Header backfill, slowest page of 500 | 138.1 ms | 140.5 ms | +2 % |
| Header backfill, 50,000 summaries in all | 7.6 s | 7.8 s | +3 % |
<!-- /perf:perf01 -->

## What is not measured here

- **The UI in the real webview.** The UI's share is guarded by `ui/e2e/large-folder.spec.ts` in Playwright's WebKit against the stub bridge, which is not the app's WKWebView. Single measurements from card perf-01 (2026-12-12, Playwright WebKit, synthetic 50,000-row folders, one run each): switching between two 50,000-row folders 23 to 36 ms from the click to the rows painted, the slowest page while scrolling through all 50,000 rows 33 ms, selecting a row 18 ms.
- **The desktop app as a whole.** Single measurements from card perf-01 (2026-12-12, release build opened on the benchmark's spread mailbox, in the background, no network): the UI asked for its first sync 333 ms after the shell started, which it does once the first page is read; after 10 minutes idle the app's processes used about 129 MB in all (memory footprint) and about 0.24 % of one core on average. The time from a click on the app icon to pixels on screen is not measured.
- **Idle processor use with a real mailbox.** Single measurements from card perf-02 (2026-12-13, release build, an IMAP test mailbox of about 17,700 messages already synced, the window in front and not touched, 10 minutes each, the app's own processes): with the newest message open, 0.31 % of one core and 19 wakeups a second before the change to the link hover timer, 0.15 % and 4 a second after it, the same as with no message open (0.15 %); with My Day shown, 0.31 % before and 0.16 % after. The first minute after launch, which includes the launch sync, used about 1.2 % before and 0.18 % after. A window that is covered or hidden uses about 0.08 % between syncs. The few minutes right after a first sync of a new account are not measured.
- **Windows and Linux.** Not measured; the builds are previews (D54).
- **Real servers and real mailboxes.** The benchmark has no network and no real mail: it measures the local work only. Real mailboxes may have older or rarer unread and flagged mail, longer previews and more addresses than the synthetic ones.
- **Other mail apps.** Not part of this benchmark; see the next section.

## Compared with other mail apps

NoMailer is compared with Apple Mail, Thunderbird and Outlook for Mac under decision D107: the same Mac, the same test mailbox (a Gmail account used only for testing), each app with a fresh profile and its default settings, measured from outside the app with system tools only. The results are recorded by `scripts/compare-apps.mjs` in [`performance/comparison.json`](performance/comparison.json); the tables between the `compare:` markers are written from it.

<!-- compare:results -->
Mailbox: a Gmail account used only for testing, holding 17,682 messages in all: 10,000 synthetic ones added for the comparison in the Inbox and 4 labels (193 with an attachment, 374.4 MiB) and the rest from earlier tests.
Measured 2026-12-14, 2026-12-13 on Apple M4 Pro, 24 GB of memory, macOS 27.3.

| App | Kept offline by default | First sync (one run) | Memory after sync (median of 3) | Idle processor use (10 min, one core) | Data on disk | App size |
|---|---|---|---|---|---|---|
| NoMailer 0.1.32 + idle CPU fix (main at fa9857e, unreleased) | Headers; bodies of the last 3 months | 344 s (0.1.32 run) | 133.8 MiB | 0.17 % | 120.1 MiB | 64 MiB |
| Apple Mail 16.0 | Not checked | 2,269.8 s (Gmail was limiting the test account) | not measured | not measured | 310.4 MiB | 12.9 MiB |
| Thunderbird 162.0 | Every message | 2,723.9 s | 1,510.1 MiB | 0.3 % | 2,507.4 MiB | 556.3 MiB |
| Outlook for Mac 16.115.3 | Part of the mail (93 MiB downloaded) | 1,220.9 s (Gmail was limiting the test account) | 323.8 MiB | 0.16 % | not measured | 1,536.2 MiB |

- NoMailer: Keeps offline: headers of every folder and message bodies of the last 3 months, up to 2 GiB (the default); on Gmail, only All Mail, Trash and Spam (D81). With every process macOS holds it responsible for, as Activity Monitor groups them: 161.6 MiB and 0.17 % idle. A release build of main at fa9857e, after 0.1.32; not released yet. It ran with its own bundle identifier; its app size is that of the 0.1.32 release bundle (this build, for Apple silicon only, is 32 MiB). First sync: the 0.1.32 run's, since the sync code did not change; this run's took 2,817 s while Gmail was limiting the test account. Idle processor use: the window was in front and the background work had ended, but the machine was not checked for input during those 10 minutes, and the two windows that were checked were dropped because the machine was used; anything else in that window could only add work, so 0.17 % is an upper bound. Card perf-02 measured 0.15 % for the same code with the window in front and untouched. The first memory sample, 60 s after the window came back to the front, was a short peak of the web engine's processes; the median leaves it out. The 0.1.32 release measured on 2026-12-13: 126.6 MiB, 0.8 % idle (145.2 MiB and 0.8 % grouped), 120.1 MiB on disk.
- Apple Mail: Keeps offline: not checked: it stored 310 MiB for a mailbox of about 922 MB on the server. Measured while Gmail was limiting the download speed of the test account, as for Outlook for Mac, so its first sync is not directly comparable. Apple Mail runs the test account in the same process as other accounts on the measuring Mac, so its memory and processor use were not measured.
- Thunderbird: Keeps offline: every message of every folder (the default, messages kept on this computer), with a search index; on Gmail each label is a folder, so a message with a label is stored again under All Mail. With every process macOS holds it responsible for, as Activity Monitor groups them: 1,571.5 MiB and 0.3 % idle. Google Calendar and Contacts were also switched on when the account was added (under 2 MB of their data). The first sync starts at the first IMAP connection, which came before the Google sign-in was finished, so it includes about a minute of that step.
- Outlook for Mac: Keeps offline: not every message: it downloaded about 93 MiB in all over IMAP, against about 922 MB on the server; which messages it keeps was not checked. With every process macOS holds it responsible for, as Activity Monitor groups them: 359.4 MiB and 0.16 % idle. Connected to Gmail over IMAP from this Mac, not through a Microsoft service. Gmail was limiting the download speed of the test account while it was measured (about 35 KB/s for most of the sync; other connections to the account were slow at the same time), after earlier runs had downloaded the mailbox, so its first sync is not directly comparable with the other apps'. The timing was started by hand at the first IMAP connection after a first start signal failed, so the first sync may be a few minutes short. Its data folder is in an app group container that macOS does not let other processes read, so its size on disk was not measured.
<!-- /compare:results -->

### Method

- **Mailbox.** A Gmail account used only for testing. 10,000 synthetic messages (`example.test` addresses) are added to it, in the Inbox and four labels, dated over two years; most are 5 to 50 KB of text and HTML, about 2 % carry one attachment of 100 KB to 2 MB, about 0.37 GB in all. `scripts/compare-mailbox.mjs` generates them from a fixed seed, appends them with IMAP `APPEND` (nothing is sent), and removes exactly them afterwards. The account also holds the messages of earlier tests; the results file gives the total the server reported. Since the server is Google's, the first sync also depends on Google's servers and the network at the time: after the first runs had downloaded the mailbox, Google limited the download speed of the test account, so a first sync measured while it did is marked as such and is not directly comparable with the others. Each app treats Gmail's labels in its own way: a message with two labels may be downloaded once or twice, and NoMailer syncs only All Mail, Trash and Spam and shows each message once (D81). How each app reached the account (IMAP from the Mac, or the maker's own service) is stated with its results.
- **Apps.** Each app is the release a user would install, with its exact version recorded: NoMailer as a release build of the commit named in its results, with its own bundle identifier so that it shares nothing with an installed copy, run with `NOMAILER_DATA_DIR` set to an empty folder; the others from their makers. The account is added by a person through each app's own setup, with default settings. What each app keeps offline by default (headers only, recent message bodies, or every message) is recorded next to its results, because it decides most of the disk size and much of the first sync.
- **One app at a time.** The other compared apps are quit; the load average is recorded at each phase.
- **First sync.** From the app's first connection to the IMAP port (for Apple Mail, from the moment its folder for the new account appears) to the last change before the account's data on disk and the network traffic of the app's processes both stay still for 60 seconds, or for 300 seconds for the runs made while Gmail was limiting the test account, during which the server paused for longer than a minute (the `quietSeconds` of each entry). Measured once per app, so it is a single run, not a median.
- **Memory.** The physical footprint (the kernel's `phys_footprint`, as `footprint` reports it) summed over the app's own processes: its main process, the helpers whose executable lies inside its bundle, and the WebKit processes (WebContent, Networking, GPU) its web views start. `scripts/compare-procinfo.c` reads it. Three samples one minute apart after the first sync, each taken while the app is in front and nobody has used the keyboard or mouse for a minute (`--user-idle 60`; macOS's `HIDIdleTime` and `lsappinfo front`); the median is kept. The same sum over every process macOS holds the app responsible for, the grouping Activity Monitor uses, is recorded too and given in the notes under the table: it adds shared system services the app asked for, such as the Metal shader compiler, which other apps use as well.
- **Idle processor use.** The processor time of the app's own processes over 10 minutes with the app open and untouched, as a percentage of one core; the Activity Monitor grouping is in the notes. The 10 minutes start once the work an app does in the background after its first sync (NoMailer downloads the bodies of recent messages) has ended, that is once its data and network have been still for 6 minutes (`--settle 360`), and only while the app is in front with no keyboard or mouse input; a window in which that stops holding is dropped and taken again. The 10 minutes right after the first sync are recorded apart.
- **Disk.** The size on disk (`du`) of the app's data folder at the end: for NoMailer the `NOMAILER_DATA_DIR` folder, for the others the folder of the new profile or account named in the results. Caches an app keeps elsewhere are not counted.
- **App size.** The size on disk of the app bundle.
- **Apple Mail.** On the measuring Mac it also holds a maintainer's own accounts in the same process, so its memory and processor use are not measured; only its first sync and the size of the one folder that appears under `~/Library/Mail` when the test account is added. No other file of Apple Mail is read. macOS's privacy protection lets other processes list `~/Library/Mail` only with Full Disk Access, which was given to the measuring process for this run and taken back afterwards. Its first sync runs from the moment the new folder appears until it has stopped growing.

### How to reproduce

The server and account come from the environment, as for the opt-in IMAP tests (`NOMAILER_DEV_IMAP_HOST`, `NOMAILER_DEV_IMAP_PORT`, `NOMAILER_DEV_IMAP_USER`, `NOMAILER_DEV_IMAP_PASSWORD`); use a test mailbox only.

```bash
node scripts/compare-mailbox.mjs plan --record     # what will be appended, and record it
node scripts/compare-mailbox.mjs seed              # resumable; --pace <ms> slows it down
node scripts/compare-mailbox.mjs status --record   # what the account holds, recorded
node scripts/compare-apps.mjs measure --app NoMailer --bundle <NoMailer.app> --data <data dir> --offline "<policy>" --settle 360 --user-idle 60
node scripts/compare-apps.mjs measure --app "Apple Mail" --bundle /System/Applications/Mail.app --new-folder-in ~/Library/Mail/V* --no-process --offline "<policy>"
node scripts/compare-mailbox.mjs clean             # deletes the seeded messages and folders
```

Load the variables of the test account first. Start `measure` before the account is added; it waits for the app and the first connection, then needs about 15 minutes after the first sync for the memory and idle samples, and with `--settle` the time the app's background work takes as well. `--quiet <s>` lengthens the stillness that ends the first sync (for a server that pauses), `--max-sync <s>` caps it, and `--started-at <time>` sets the start by hand for a run restarted during the sync; the header of `scripts/compare-apps.mjs` describes every option.
