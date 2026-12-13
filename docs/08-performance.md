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
<!-- /perf:current -->

## Across releases

The median of the main steps for each measured release, oldest first. A dash means that release's benchmark did not have the step yet.

<!-- perf:history -->
<!-- /perf:history -->

## A regression and its fix: pinned mail (card perf-01)

Pinning (card ux-56, 2026-11-28) puts pinned messages and conversations at the top of every folder page. To find them, each page first read the folder's pinned rows; in every order except by date the database walked the whole folder's sort index to do so, and the pinned conversations were looked up once per message of the folder. Every page, in every order, paid 5 to 25 ms more, and nothing missed its budget, so the benchmark still passed and the regression went unnoticed for two weeks. Card perf-01 (2026-12-12) found it by comparing with the November numbers and made the pinned part read only the pinned rows (`email_mailboxes_pinned`, and the pinned threads' messages for conversations); a store test now counts the database steps of both queries, so the walk cannot come back unseen. Rows and order did not change.

Before is the last release with the regression, after is the first commit with the fix:

<!-- perf:perf01 -->
<!-- /perf:perf01 -->

## What is not measured here

- **The UI in the real webview.** The UI's share is guarded by `ui/e2e/large-folder.spec.ts` in Playwright's WebKit against the stub bridge, which is not the app's WKWebView. Single measurements from card perf-01 (2026-12-12, Playwright WebKit, synthetic 50,000-row folders, one run each): switching between two 50,000-row folders 23 to 36 ms from the click to the rows painted, the slowest page while scrolling through all 50,000 rows 33 ms, selecting a row 18 ms.
- **The desktop app as a whole.** Single measurements from card perf-01 (2026-12-12, release build opened on the benchmark's spread mailbox, in the background, no network): the UI asked for its first sync 333 ms after the shell started, which it does once the first page is read; after 10 minutes idle the app's processes used about 129 MB in all (memory footprint) and about 0.24 % of one core on average. The time from a click on the app icon to pixels on screen is not measured.
- **Windows and Linux.** Not measured; the builds are previews (D54).
- **Real servers and real mailboxes.** The benchmark has no network and no real mail: it measures the local work only. Real mailboxes may have older or rarer unread and flagged mail, longer previews and more addresses than the synthetic ones.
- **Other mail clients.** Not measured, so not compared (D106).
