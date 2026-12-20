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

## Memory under repeated use (card perf-11)

The comparison below reads memory after a first sync and after hours idle. Neither says whether memory grows with use. The founder's rule is that 100 to 200 MiB is acceptable and that memory must not keep growing or leak. Two opt-in soak tests repeat heavy use and fail when the footprint does not level off. Synthetic data only; no server, no network, nothing written to the application's data directory.

**What is repeated and sampled.**

- **Core** (`soak_core`, `crates/store-sqlite/tests/soak_core.rs`): 2,000 rounds through the core, the SQLite store (a temporary database) and a scripted in-memory backend. Each round applies an incremental sync with 5 new, 5 changed and 5 removed messages (the mailbox stays at 600 messages, so growth of the data is not mistaken for growth of the process), opens three HTML bodies (fetch, store, render), lists the three folders as conversations, queues two flag changes and runs them, and searches. The process's physical footprint (`phys_footprint`, the counter `scripts/compare-procinfo.c` reads) and the allocator's bytes in use are sampled every 100 rounds. It runs in a debug build.
- **UI** (`NOMAILER_SOAK_UI=1` on `shell_ui`, `apps/desktop/tests/shell_ui/soak.rs`, `soak.init.js`): the built UI with the stub bridge in one hidden window of the real WKWebView, under the app's policy, on 400 messages in each of six folders, 24 HTML bodies of 1 to 40 KB with pictures and tables, 600 contacts and about 150 events a window. Each round switches folder and opens a different message; every 4th round goes Mail, Calendar, Contacts, Mail; every 5th round asks for a new message (the desktop app opens a window for it, so the stub only answers); every 3rd searches and clears. Before each sample the harness waits, asks WebKit to collect JavaScript garbage (the private `_garbageCollectJavaScriptObjectsForTesting` of the process pool, called only if present; the run says whether it was) and waits again. It then samples the footprint of the harness process, of the page's WebContent process (named through `_webProcessIdentifier`) and of the GPU and Networking services of the same owner. `NOMAILER_SOAK_ONLY=open,modules,composer,docked,search` limits the activities (`docked` is the web client's composer panel, not used by the desktop app); `NOMAILER_SOAK_ROUNDS` and `NOMAILER_SOAK_EVERY` set the length. The harness's own records (the stub's call log) are cleared every sample.
- The page also keeps weak references to the message frames and composer editors it creates and reports, after each collection, how many are still held. This tells a JavaScript leak (objects held) from native growth (nothing held, footprint still up).

**Pass rule.** After a warm-up (the first 600 rounds of the core, the first 300 of the UI) the footprint must level off: the least-squares slope of the later samples stays under the limit, and the last sample is within a stated percentage of the first after the warm-up. Limits: core, 0.5 MiB per 1,000 rounds and 5 %, set from the runs below (the footprint is flat there, so the limit is a margin for noise, not a measured drift); UI (WebContent and total), 25 MiB per 1,000 rounds and 15 %, provisional: about twice the drift of the best-behaved activity in the runs below, which the Calendar and Contacts visits exceed several times over. The UI's footprint is a sawtooth of 10 to 30 MiB around its trend, so the slope is judged over at least seven samples. Only the WebContent process and the total decide in the UI test; the others are printed. Numbers only are printed.

**How to run** (macOS; the UI test needs `npm --prefix ui run build:e2e` first; both take from 1 to 70 minutes and are never part of `scripts/ci.sh`):

```
cargo test -p nomailer-store-sqlite --test soak_core -- --ignored --nocapture
NOMAILER_SOAK_UI=1 NOMAILER_SOAK_ROUNDS=1000 NOMAILER_SOAK_EVERY=100 cargo test -p nomailer-desktop --test shell_ui
```

**Results (2026-12-20, macOS, debug builds, one run each unless stated; raw logs in the maintainers' notes).**

- **Core: passes, flat.** 2,000 rounds: footprint 5.7 MiB at the start, 9.1 MiB at round 600 (after warm-up), 8.5 MiB at round 2000, slope -0.32 MiB per 1,000 rounds; the allocator's bytes in use 3.5 MiB from round 200 to the end, slope 0.00. A first version of the loop that let the mailbox grow by three messages a round grew 4 MiB per 1,000 rounds in the allocator, so the test does detect growth.
- **UI: the WebContent process keeps growing under repeated use; the test fails.** The footprint of the harness process stays near 26 to 28 MiB (a drift of about 3 MiB per 1,000 rounds from the harness's own web-view calls). The WebContent process starts at 57 to 72 MiB and the GPU process at 20 to 30 MiB. The first full mix (docked composer, 1,000 rounds): WebContent 170 MiB at round 100, 176 MiB at round 800, then 238 and 328 MiB at rounds 900 and 1,000. The second mix (composer through a window, as in the app, stopped by its time limit after 800 rounds): 89 MiB at round 100, about 190 to 210 MiB from round 200 to 600, 242 and 277 MiB at rounds 700 and 800. By activity, in separate runs: opening messages alone 82 MiB at round 200 and 93 MiB at round 1000 (peaks to 110, about +13 MiB per 1,000 rounds); searching alone 70 MiB at round 100 and 111 MiB at round 900; the docked composer alone (the web client's panel) about 0.1 MiB per composer opened, 89 MiB at round 50 and 124 MiB at round 400, and in an earlier run a step of 63 MiB at round 800; Calendar, Mail alone 100 MiB after 50 visits, 177 MiB after 150, 245 MiB after 500; Contacts, Mail alone flat at 75 to 78 MiB for 150 visits, then 120 MiB and 170 to 176 MiB after 350 to 500.
- **What the growth is not (evidence).** After each collection the harness counts the message frames, composer editors and Calendar roots it created that are still held: none are (for example 200 of 200 Calendar roots collected, 400 of 400 composer editors; the last composer's To field is held while it is the last), and the number of DOM nodes after each visit stays at 756 to 798. So the page does not keep its components alive; what stays is in WebKit's native memory or in the JavaScript heap behind them (data kept by a cache, for instance), which this test cannot tell apart. After the rounds, waiting 20 to 40 seconds with a collection gives part of it back (Calendar: 123 MiB at the end of the rounds, 102 MiB 20 seconds later, 72 MiB at the start; Contacts: 126 and 120 MiB), so part is the allocator holding pages back and part is retained.
- **Calendar alone, 1,500 visits (follow-up, same day): the growth levels off.** WebContent 73 MiB at the start, 96, 117, 148, 161, 162, 172, 177, 184, 211 and 220 MiB after 100 to 1,000 visits, then 207, 217, 242, 229 and 223 MiB after 1,100 to 1,500 (a sawtooth of about 15 MiB around 220; 223 MiB 40 seconds after the last visit). The stub answers every visit with the same events (same ids and times), so fresh data does not explain it; the stub's subscriptions stay at 17 from the first sample to the last, so no listener is left behind; reading `ui/src` found no module-level cache, map or object URL in the Calendar or Contacts code, and the `window` listeners, observer and timers it adds are removed on destroy. This reading was wrong: see the longer runs below.
- **Contacts and the module switch (follow-up, same day): growth that does not level off, independent of the data.** Contacts alone, 1,500 visits: 74, 78, 82, 111, 117, 120, 104, 131, 136, 142, 127 (visit 1000), 131, 137, 143, 148, 175 MiB. With the stub returning no contacts at all (`NOMAILER_SOAK_CONTACT_ROWS=0`) it is the same: 73 to 205 MiB after 900 visits. Hopping Calendar, Contacts, Calendar and so on without ever returning to Mail (`NOMAILER_SOAK_ONLY=hop`, no contacts): 73, 91, 121, 120, 135, 150, 177, 235, 225, 235, 256, 275, 290 MiB at visits 0, 250, ... 3,000, then 351, 373 and 368 MiB at 3,500, 3,750 and 4,000 (368 MiB after 40 more seconds); with the stub's call log cleared every round the first 1,000 visits are the same (73 to 148 MiB). A control that builds and removes a 600-row DOM tree with listeners and no app code (`NOMAILER_SOAK_ONLY=control`, 1,750 rounds) stays between 74 and 107 MiB (one sample of 470 MiB at round 1,000, back to 74 MiB at the next). So the growth comes from mounting and unmounting the Calendar and Contacts views, not from their data, the return to the message list, the stub's records or WebKit's behaviour in a hidden window. It is about 0.07 MiB per visit on average and had not levelled off at 4,000 visits; the earlier 1,500-visit Calendar run that seemed to level off at about 220 MiB is not a ceiling, then. The cause is not found: the components are collected (WeakRef), the stub's subscription count is constant, and the code adds no module-level cache; what remains is to bisect the views themselves (for instance a module that mounts a bare shell, then each child) with a heap snapshot or by removing parts in a development build.
- **Bisect of the module switch (follow-up, same day): not found.** A probe that wrapped `addEventListener` showed every command bar of every Calendar or Contacts visit still alive after a collection; that was the probe's own records (they hold the listeners' closures). Without it, 1 of 400 command bars is alive (the current one), so the page keeps no detached view. Hopping with the command bar's observers removed, or without its roving-toolbar action (temporary edits, reverted), grew as before (73 to about 180 MiB after 1,000 hops, against 135 to 148 without edits). The growth is therefore native memory behind elements that have been collected, tied to mounting and unmounting the Calendar and Contacts views but not to the command bar's observers or its roving action, and not seen with a plain DOM build and teardown. The harness options are `NOMAILER_SOAK_ONLY=hop`, `control` and, for the listener probe, `listeners`.
- **Bisect with empty module shells (follow-up): the growth sits with the week grid, not with the module switch.** Hopping between Calendar and Contacts 800 times (`NOMAILER_SOAK_ONLY=hop,noprobe`, temporary edits of `App.svelte` and `Calendar.svelte`, reverted; WebContent in MiB at hop 0, 200, 400, 600, 800): two empty shells 72.5, 57.0, 62.9, 68.1, 73.0 (the module switch, rail and `App.svelte` do not grow); Calendar real with an empty Contacts 72.2, 74.5, 68.4, 76.0, 100.0; Contacts real with an empty Calendar 73.2, 55.3, 60.4, 65.7, 80.9. Inside Calendar, without `TimeGrid` and `MonthGrid` 73.2, 55.5, 60.3, 64.6, 69.8, and without `TimeGrid` alone 73.3, 55.3, 65.2, 68.2, 71.9 (flat), against 71.9, 75.5, 84.6, 78.7, 87.8 without `MonthGrid` alone. So `TimeGrid`, the default week view, accounts for most of it. Inside `TimeGrid`, none of these alone removed it: constant hour labels instead of `toLocaleTimeString` (106.9 at 800), no events drawn (110.1), no `ResizeObserver` effect (123.0), an empty markup with the script and its effects kept (91.5). Runs vary by 20 MiB or more between repeats, so the last four are not told apart; the growth is probably spread over the grid's DOM and its effects rather than one leak. Not tried: the hour gutter and columns on their own, `MiniMonth`, `CommandBar` removed from Calendar, `MyDayPane`, Contacts' list and detail. Contacts alone grows about a third as much.
- **Not established.** Whether the mix and Contacts also settle (only the Calendar was run past 1,000 rounds); whether the desktop app, which composes in windows of its own and uses the real bridge, behaves the same; whether it comes from the app's code, from the stub's data (the stub returns a fresh 150 events or 600 contacts on each visit) or from WebKit in a hidden window. A heap snapshot in Web Inspector on a development build of the app, repeating Calendar visits, is the next step.


## What is not measured here

- **The UI in the real webview.** The UI's share is guarded by `ui/e2e/large-folder.spec.ts` in Playwright's WebKit against the stub bridge, which is not the app's WKWebView. Single measurements from card perf-01 (2026-12-12, Playwright WebKit, synthetic 50,000-row folders, one run each): switching between two 50,000-row folders 23 to 36 ms from the click to the rows painted, the slowest page while scrolling through all 50,000 rows 33 ms, selecting a row 18 ms.
- **The desktop app as a whole.** Single measurements from card perf-01 (2026-12-12, release build opened on the benchmark's spread mailbox, in the background, no network): the UI asked for its first sync 333 ms after the shell started, which it does once the first page is read; after 10 minutes idle the app's processes used about 129 MB in all (memory footprint) and about 0.24 % of one core on average. The time from a click on the app icon to pixels on screen is not measured.
- **Idle processor use with a real mailbox.** Single measurements from card perf-02 (2026-12-13, release build, an IMAP test mailbox of about 17,700 messages already synced, the window in front and not touched, 10 minutes each, the app's own processes): with the newest message open, 0.31 % of one core and 19 wakeups a second before the change to the link hover timer, 0.15 % and 4 a second after it, the same as with no message open (0.15 %); with My Day shown, 0.31 % before and 0.16 % after. The first minute after launch, which includes the launch sync, used about 1.2 % before and 0.18 % after. A window that is covered or hidden uses about 0.08 % between syncs. The few minutes right after a first sync of a new account are not measured.
- **Windows and Linux.** Not measured; the builds are previews (D54).
- **Real servers and real mailboxes.** The benchmark has no network and no real mail: it measures the local work only. Real mailboxes may have older or rarer unread and flagged mail, longer previews and more addresses than the synthetic ones.
- **Other mail apps.** Not part of this benchmark; see the next section.

## Compared with other mail apps

NoMailer is compared with other mail apps under decisions D107 to D110: the same Mac, the same test mailbox on a Stalwart test server run by the maintainers, each app with a fresh profile and its default settings, measured from outside the app with system tools only. The comparison is being measured again on that server; the results measured earlier on a Gmail account were withdrawn because the conditions differed between the apps (D108). Results are recorded by `scripts/compare-apps.mjs` in [`performance/comparison.json`](performance/comparison.json); the tables between the `compare:` markers are written from it.

<!-- compare:results -->
Mailbox: a test mailbox holding 60,006 messages in all (584.9 MiB): 10,000 synthetic ones added for the comparison in the Inbox and 4 other folders (193 with an attachment, 374.4 MiB) and 50,006 messages held before the seeding, which other tests of the project use and which are synced too.
Measured 2026-12-15, 2026-12-16, 2026-12-17 on Apple M4 Pro, 24 GB of memory, macOS 27.3.

JMAP round:

| App | Kept offline by default | First sync (median of 3 runs, min to max) | Received during first sync (median) | Memory after sync (median of 3) | Idle processor use (median of three 10-min windows, one core) | Data on disk | App size |
|---|---|---|---|---|---|---|---|
| NoMailer build 5470297, after 0.1.32 | Last 3 months | 100.5 s (99.5 to 100.6) | 123.7 MiB | 167.3 MiB | 0.1 % | 186.6 MiB | 32.1 MiB |
| NoMailer build e30b09a, after 0.1.32 (every message kept offline, not the default) | All messages | 4,948.8 s (4,909.9 to 5,132) | 658.4 MiB | 147.6 MiB | 0.09 % | 923.1 MiB | 32.1 MiB |
| NoMailer build 5470297, after 0.1.32 (Download speed: Fast, not the default) | Last 3 months, Fast | 46.1 s (45.1 to 83.1) | 123.7 MiB | 177.3 MiB | 0.12 % | 186.6 MiB | 32.1 MiB |
| Allodia 0.17.0 | Last 6 months | 21.6 s (19.5 to 24.7) | 168.2 MiB | 140.3 MiB | 0.01 % | 305.9 MiB | 28.2 MiB |

- NoMailer, JMAP round: Keeps offline: Message contents of the last 3 months, up to 2 GB; older ones when opened. With every process macOS holds it responsible for, as Activity Monitor groups them: 174.7 MiB and 0.1 % idle. Release build of main at 5470297 (unreleased; its bundle reads 0.1.32). The test account was already added when the app was opened (a way of starting it, not a change of method). The server's empty Templates folder is not stored, by design (D62).
- NoMailer (every message kept offline, not the default), JMAP round: Keeps offline: Every message's contents kept offline (Offline mail set to All and No limit right after the account was added); not the default. With every process macOS holds it responsible for, as Activity Monitor groups them: 171.8 MiB and 0.1 % idle. Release build of main at e30b09a (unreleased; its bundle reads 0.1.32). Offline mail is set to All and No limit in Settings right after the account is added, within the timed sync. The server's empty Templates folder is not stored, by design (D62).
- NoMailer (Download speed: Fast, not the default), JMAP round: Keeps offline: Message contents of the last 3 months, up to 2 GB; older ones when opened (Download speed set to Fast; not the default). With every process macOS holds it responsible for, as Activity Monitor groups them: 184.8 MiB and 0.12 % idle. Release build of main at 5470297 (unreleased; its bundle reads 0.1.32). The test account was already added when the app was opened, with Download speed set to Fast before it started (a way of starting it, not a change of method). Run 1 was the first connection to the server after several idle hours. The server's empty Templates folder is not stored, by design (D62).
- Allodia, JMAP round: Keeps offline: Allodia's default, unchanged: Sync depth 6 months, Message size Any size (as its account settings show). With every process macOS holds it responsible for, as Activity Monitor groups them: 160.9 MiB and 0.01 % idle. In its first run Allodia connected to the test server about a second after it started, before any account was added, and held the connection for about three minutes; in its second run it did not. Each run is timed from the first new connection after 60 s without one, and its bytes are counted from then. NoMailer's default keeps the headers of every message and the contents of the last 3 months; Allodia's default sync depth is 6 months. Whether Allodia keeps the headers of messages older than 6 months is not verified.
<!-- /compare:results -->

### Method

- **Mailbox.** One test mailbox on a Stalwart test server run by the maintainers, which does not limit the download speed of an account. 10,000 synthetic messages (`example.test` addresses) are added to it, in the Inbox and four other folders, dated over two years; most are 5 to 50 KB of text and HTML, about 2 % carry one attachment of 100 KB to 2 MB, about 0.37 GB in all. `scripts/compare-mailbox.mjs` generates them from a fixed seed, adds them without sending anything, and removes exactly them afterwards. What the mailbox held before the seeding is counted, and the results file gives the total the server reported.
- **Two rounds.** A JMAP round compares NoMailer over JMAP with desktop apps that offer JMAP and connect to any server, first Allodia Mail & Calendar; none of the apps of the IMAP round offers JMAP. An IMAP round compares NoMailer over IMAP with Thunderbird, Outlook for Mac and Apple Mail. Every app of a round is measured on the same mailbox in the same round; the two NoMailer rows show what the protocol alone changes.
- **NoMailer's download speed (D109).** NoMailer is measured with its default settings, which download in the background at the Standard speed. A second NoMailer row may be measured with the Download speed set to Fast (Settings, Offline mail, Advanced); that row says that Fast is a setting and not the default, and the default row is always published beside it. The other apps offer no such setting, so their default is their full speed.
- **Apps.** Each app is the release a user would install, with its exact version recorded: NoMailer as a release build of the commit named in its results, with its own bundle identifier so that it shares nothing with an installed copy, run with `NOMAILER_DATA_DIR` set to an empty folder; the others from their makers. The account is added by a person through each app's own setup, with default settings. What each app keeps offline by default (headers only, recent message bodies, or every message) is recorded next to its results, because it decides most of the disk size and much of the first sync. Where NoMailer's settings allow it, a second NoMailer row keeps every message offline, so that it can be compared with apps that download everything; that row is marked as not the default.
- **One app at a time.** The other compared apps are quit; the load average is recorded at each phase.
- **First sync.** From the app's first connection to the server (for Apple Mail, from the moment its folder for the new account appears) to the last change before the account's data on disk and the network traffic of the app's processes both stay still for 60 seconds. Measured three times per app, each time with a fresh profile; the median is given with the minimum and maximum. The bytes the app's processes received from the network are recorded with it, since an app that downloads more takes longer for that reason alone. They are counted by one `nettop -P` that runs for the whole measurement, whose counts keep what closed connections received; a single `nettop` sample counts only the connections still open. The first connection is looked for four times a second.
- **Memory.** The physical footprint (the kernel's `phys_footprint`, as `footprint` reports it) summed over the app's own processes: its main process, the helpers whose executable lies inside its bundle, and the WebKit processes (WebContent, Networking, GPU) its web views start. `scripts/compare-procinfo.c` reads it. Three samples one minute apart after the first sync, each taken while the app is in front and nobody has used the keyboard or mouse for a minute (`--user-idle 60`; macOS's `HIDIdleTime` and `lsappinfo front`); the median is kept. The same sum over every process macOS holds the app responsible for, the grouping Activity Monitor uses, is recorded too and given in the notes under the table: it adds shared system services the app asked for, such as the Metal shader compiler, which other apps use as well.
- **Idle processor use.** The processor time of the app's own processes over 10 minutes with the app open and untouched, as a percentage of one core; the median of three such windows is kept, and the Activity Monitor grouping is in the notes. The windows start once the work an app does in the background after its first sync (NoMailer downloads the bodies of recent messages) has ended, that is once its data and network have been still for 6 minutes (`--settle 360`), and count only while the app is in front with no keyboard or mouse input; a window in which that stops holding is dropped and taken again. The 10 minutes right after the first sync are recorded apart.
- **Disk.** The size on disk (`du`) of the app's data folder at the end: for NoMailer the `NOMAILER_DATA_DIR` folder, for the others the folder of the new profile or account named in the results. Caches an app keeps elsewhere are not counted.
- **App size.** The size on disk of the app bundle.
- **Steady use (D110).** Measured after the first sync, with the app open and untouched, by `compare-apps.mjs steady`, one run of about 4.6 hours per app and row, three runs per row; the median of the runs is kept. (1) *New mail:* once the app's data and network have been still for 6 minutes, a second test account on the same server sends ten synthetic messages (`example.test` subjects and bodies; `scripts/compare-steady-mail.mjs`, which marks them with a header so that exactly they are deleted afterwards) to the measured account, one every 5 minutes. For each, the time from the end of the submission (the server's answer to `EmailSubmission/set`) to the first change of a file in the app's data folder after it is recorded (the modification time the file got when the app wrote, found by looking at the files' modification times and sizes every 200 ms; the median time of one look is recorded with the result); the table gives the median of the runs' medians with the minimum and maximum over every message, and the number of messages not seen within the wait. This is the time until the app has stored the message, not until it shows it, and the script never opens the app's data: it reads modification times and sizes only (file system events were tried and delivered none for an app's writes to its database). How the app learns of new mail (push, or a polling interval) is taken from its settings or documentation and stated beside the result. The number of changes of the data folder during the idle hour is stated too, since an app that writes to its data for other reasons can look quicker than it is. (2) *Network while idle:* the bytes the app's processes sent and received over one hour with no new mail, counted by the same `nettop -P` as the first sync, in ten-minute steps. (3) *After hours:* memory and idle processor use taken as in the two bullets above (three samples a minute apart, three 10-minute windows, the app's own processes), once the app has been open four hours since its first sync, with the new-mail messages received meanwhile. Nobody uses the machine during a run and the Mac is kept awake by a `caffeinate -i` the script holds; a stall of the script or the Mac is recorded, and a run in which the app quit or restarted is void. Trial runs are never published (`--dry-run`). Not yet measured; the tables below show the rows that are.
- **Apple Mail.** On the measuring Mac it also holds a maintainer's own accounts in the same process, so its memory and processor use are not measured; only its first sync and the size of the one folder that appears under `~/Library/Mail` when the test account is added. No other file of Apple Mail is read. macOS's privacy protection lets other processes list `~/Library/Mail` only with Full Disk Access, which is given to the measuring process for the run and taken back afterwards. Its first sync runs from the moment the new folder appears until it has stopped growing.

### How to reproduce

The server and account come from the environment, as for the opt-in tests; use a test mailbox only. Over JMAP: `NOMAILER_DEV_URL`, `NOMAILER_DEV_USER`, `NOMAILER_DEV_PASSWORD`; over IMAP: `NOMAILER_DEV_IMAP_HOST`, `NOMAILER_DEV_IMAP_PORT`, `NOMAILER_DEV_IMAP_USER`, `NOMAILER_DEV_IMAP_PASSWORD`. Both seed the same messages, so the mailbox can be seeded over one protocol and measured over both.

```bash
node scripts/compare-mailbox.mjs plan --record           # what will be added, and record it
node scripts/compare-mailbox.mjs status --jmap           # what the account holds before the seeding
node scripts/compare-mailbox.mjs seed --jmap             # resumable; without --jmap it uses IMAP APPEND
node scripts/compare-mailbox.mjs status --jmap --record  # what the account holds, recorded
# JMAP round, three runs per app, each with a fresh profile (--sync-only skips memory and idle use):
node scripts/compare-apps.mjs measure --app NoMailer --round JMAP --bundle <NoMailer.app> --data <data dir> --offline "<policy>" --port 443 --server-env NOMAILER_DEV_URL --settle 360 --user-idle 60
node scripts/compare-apps.mjs measure --app NoMailer --round JMAP --bundle <NoMailer.app> --data <data dir> --offline "<policy>" --port 443 --server-env NOMAILER_DEV_URL --sync-only
# IMAP round:
node scripts/compare-apps.mjs measure --app Thunderbird --round IMAP --bundle /Applications/Thunderbird.app --data <profile dir> --offline "<policy>" --server-env NOMAILER_DEV_IMAP_HOST --settle 360 --user-idle 60
node scripts/compare-apps.mjs measure --app "Apple Mail" --round IMAP --bundle /System/Applications/Mail.app --new-folder-in ~/Library/Mail/V* --no-process --offline "<policy>"
# Steady use (D110), on the app after its first sync, three runs per row, about 4.6 hours each; the second test account is in NOMAILER_DEV_USER2 and NOMAILER_DEV_PASSWORD2:
node scripts/compare-apps.mjs steady --app NoMailer --round JMAP --bundle <NoMailer.app> --data <data dir> --server-env NOMAILER_DEV_URL --port 443 --learns "<push, or the polling interval, from the app's settings>"
node scripts/compare-steady-mail.mjs clean               # only if a run was stopped before it deleted its messages
node scripts/compare-apps.mjs --update-doc               # rewrites the tables above
node scripts/compare-mailbox.mjs clean --jmap            # deletes the seeded messages and folders
```

Load the variables of the test account first. Start `measure` before the account is added; it waits for the app and its first connection to the test server (`--server-env` names the variable that holds the server's address; it is resolved at the start and never printed or recorded), then needs about 40 minutes after the first sync for the memory samples and the three idle windows, and with `--settle` the time the app's background work takes as well. Each `measure` adds one run to the app's row; `--variant <text>` makes a second row for the same app, such as NoMailer keeping every message offline, and `--run <n>` measures run n again. `--port <n>` sets the port whose first connection starts the timing (993 by default), `--quiet <s>` lengthens the stillness that ends the first sync, `--max-sync <s>` caps it, and `--started-at <time>` sets the start by hand for a run restarted during the sync; the header of `scripts/compare-apps.mjs` describes every option.
