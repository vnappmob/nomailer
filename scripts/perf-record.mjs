#!/usr/bin/env node
// Records the store benchmark `perf_50k` into docs/performance/results.json
// (D106). Runs the benchmark of a checkout several times in a release build,
// parses the `PERF <label>: <ms> ms (budget <n> ms)` lines it prints, and adds
// or replaces the entry for that checkout's commit. Numbers are never typed by
// hand: this script is the only writer of the file's entries.
//
// Usage (from the repository root):
//   node scripts/perf-record.mjs [--runs N] [--prefetch] [--dir <checkout>]
//                                [--label <text>] [--log-dir <dir>]
//   node scripts/perf-record.mjs --dir <checkout> --skipped "<reason>"
//   node scripts/perf-record.mjs --parse <log file>
//
//   --runs N        runs of the benchmark (default 3; the entry keeps the
//                   median, min and max of each step)
//   --prefetch      also run `perf_50k_prefetch` (some minutes a run)
//   --dir <path>    the checkout whose own benchmark is run (default: this
//                   one); used to measure an older release from a worktree
//                   of its tag. The result is written to this checkout's file.
//   --label <text>  how the entry is named (default: the release `0.1.32` when
//                   the commit is tagged `v0.1.32`, else `main after 0.1.32`)
//   --release       record the checkout as the release of its version even
//                   though it is not tagged yet (before tagging a release)
//   --log-dir <dir> keep each run's raw output there
//   --skipped <why> record that the checkout's benchmark could not be
//                   measured, and why, without running it
//   --parse <file>  print the steps parsed from a saved output and exit
//   --names-only    rewrite the step names in the file from STEPS and exit
//   --update-doc    rewrite the tables of docs/08-performance.md from the file
//   --remove <sha>  remove the entry of a commit (for one recorded by mistake)
//
// Prints numbers only. No dependencies beyond Node.js.

import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const RESULTS = path.join(ROOT, "docs/performance/results.json");

// The step keys shown to readers, with their names. A key is the section of the
// benchmark and the slug of the label it prints. When a label is reworded but
// measures the same thing, add the old key to ALIASES; when what it measures
// changed, leave it a separate key.
const STEPS = {
  "spread/launch-open-folders-inbox-conversations-200": {
    name: "Open the app: folders and the first 200 conversations",
    group: "Mail list",
  },
  "spread/folder-switch-inbox-200-conversations": { name: "Switch folder (Inbox, 200 conversations)", group: "Mail list" },
  "spread/folder-switch-archive-200-conversations": { name: "Switch folder (Archive, 200 conversations)", group: "Mail list" },
  "spread/folder-switch-inbox-200-messages": { name: "Switch folder (Inbox, 200 messages)", group: "Mail list" },
  "spread/scroll-slowest-page": { name: "Scroll 10 pages of conversations, slowest page", group: "Mail list" },
  "spread/scroll-total": { name: "Scroll 10 pages of conversations, all pages", group: "Mail list" },
  "spread/refresh-with-2000-conversations-shown": { name: "Refresh with 2,000 conversations shown", group: "Mail list" },
  "spread/page-of-200-messages-at-offset-29800-oldest": { name: "Jump to the oldest page of the Inbox", group: "Mail list" },
  "spread/page-of-200-conversations-by-subject-descending-false-at-offset-2000": {
    name: "Sort by subject: conversations at row 2,000",
    group: "Mail list",
  },
  "spread/page-of-200-messages-by-from-descending-false-at-offset-10000": {
    name: "Sort by sender: messages at row 10,000",
    group: "Mail list",
  },
  "spread/filtered-unread-first-page-of-200-conversations": { name: "Show only unread: first 200 conversations", group: "Mail list" },
  "unified/allinboxes-over-3-accounts-200-conversations-at-offset-2000": {
    name: "All Inboxes over 3 accounts: conversations at row 2,000",
    group: "Mail list",
  },
  "unified/unread-over-3-accounts-by-subject-200-messages": { name: "Unread over 3 accounts, by subject", group: "Mail list" },
  "spread/open-message-conversation-body-render-60-kb-html": { name: "Open a message (60 KB of HTML)", group: "Reading" },
  "spread/search-common-word-invoice-limit-200": { name: "Search a common word", group: "Search" },
  "spread/search-prefix-numb-limit-200": { name: "Search a word prefix", group: "Search" },
  "spread/search-two-words-meeting-review-limit-200": { name: "Search two words", group: "Search" },
  "spread/sync-of-a-change-1-new-1-changed-500-pending-recount": {
    name: "Apply a sync with 500 changes pending",
    group: "Sync",
  },
  "single/launch-open-folders-inbox-conversations-200": {
    name: "Open the app, 50,000 messages in one folder",
    group: "Mail list",
  },
  "single/scroll-slowest-page": { name: "Scroll, 50,000 in one folder, slowest page", group: "Mail list" },
  "backfill/backfill-slowest-page": { name: "Header backfill, slowest page of 500", group: "Background" },
  "backfill/backfill-total": { name: "Header backfill, 50,000 summaries in all", group: "Background" },
  "prefetch/prefetch-p95": { name: "Body prefetch, one step (95th percentile)", group: "Background" },
};

// The steps of the history table, in this order, with short column names.
const HISTORY = [
  ["spread/launch-open-folders-inbox-conversations-200", "Open the app"],
  ["spread/folder-switch-inbox-200-conversations", "Switch folder"],
  ["spread/scroll-slowest-page", "Scroll, slowest page"],
  ["spread/page-of-200-conversations-by-subject-descending-false-at-offset-2000", "Sort by subject"],
  ["spread/search-prefix-numb-limit-200", "Search a prefix"],
  ["spread/sync-of-a-change-1-new-1-changed-500-pending-recount", "Apply a sync"],
  ["backfill/backfill-slowest-page", "Backfill, slowest page"],
];

// Old key -> current key, for labels reworded without a change in what they measure.
const ALIASES = {};

// Steps whose budget applies to one figure of a line that prints several.
const SECTIONS = [
  [/five folders/i, "spread"],
  [/three accounts|unified/i, "unified"],
  [/one folder/i, "single"],
  [/backfill/i, "backfill"],
  [/prefetch/i, "prefetch"],
];

function slug(s) {
  return s
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
}

function toMs(value, unit) {
  const n = Number(value);
  return unit === "s" ? n * 1000 : n;
}

/** Parses one run's output into { key: { label, ms, budget? } }. */
export function parse(text) {
  const steps = {};
  let section = "other";
  const put = (label, ms, budget) => {
    let key = `${section}/${slug(label)}`;
    key = ALIASES[key] ?? key;
    let k = key;
    for (let i = 2; steps[k]; i++) k = `${key}-${i}`;
    steps[k] = { label, ms, ...(budget ? { budget: Number(budget) } : {}) };
  };
  for (const raw of text.split("\n")) {
    // libtest may print "test perf_50k ... " on the same line before the test's first output.
    const m = raw.match(/(?:^|\.\.\. )PERF (.*)$/);
    if (!m) continue;
    const line = m[1].trim();
    const header = line.match(/^== (.*) ==$/);
    if (header) {
      section = SECTIONS.find(([re]) => re.test(header[1]))?.[1] ?? slug(header[1]);
      continue;
    }
    const budget = line.match(/\(budget (\d+) ms\)$/)?.[1];
    // "<label>: ... <n> ms|s in all, slowest page <n> ms (budget ...)"
    const paged = line.match(/^([^:]+): .*?([\d.]+) (ms|s) in all, slowest page ([\d.]+) ms/);
    if (paged) {
      put(`${paged[1]} total`, toMs(paged[2], paged[3]));
      put(`${paged[1]} slowest page`, Number(paged[4]), budget);
      continue;
    }
    // "prefetch: ... per step median <n> ms, p95 <n> ms, slowest <n> ms; ..."
    const steps95 = line.match(/^([^:]+): .*per step median ([\d.]+) ms, p95 ([\d.]+) ms, slowest ([\d.]+) ms/);
    if (steps95) {
      put(`${steps95[1]} median`, Number(steps95[2]));
      put(`${steps95[1]} p95`, Number(steps95[3]), budget);
      put(`${steps95[1]} slowest`, Number(steps95[4]));
      continue;
    }
    const plain = line.match(/^(.+): ([\d.]+) ms(?: \(budget (\d+) ms\))?$/);
    if (plain) put(plain[1], Number(plain[2]), plain[3]);
  }
  return steps;
}

function args(argv) {
  const out = { runs: 3, prefetch: false, dir: ROOT };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`${a} needs a value`);
      return argv[++i];
    };
    if (a === "--runs") out.runs = Number(next());
    else if (a === "--prefetch") out.prefetch = true;
    else if (a === "--dir") out.dir = path.resolve(next());
    else if (a === "--label") out.label = next();
    else if (a === "--release") out.release = true;
    else if (a === "--log-dir") out.logDir = path.resolve(next());
    else if (a === "--skipped") out.skipped = next();
    else if (a === "--parse") out.parse = next();
    else if (a === "--names-only") out.namesOnly = true;
    else if (a === "--update-doc") out.updateDoc = true;
    else if (a === "--remove") out.remove = next();
    else throw new Error(`unknown argument ${a}`);
  }
  if (!Number.isInteger(out.runs) || out.runs < 1) throw new Error("--runs must be a positive integer");
  return out;
}

const git = (dir, ...a) => execFileSync("git", ["-C", dir, ...a], { encoding: "utf8" }).trim();

function describe(dir, label, forceRelease) {
  const commit = git(dir, "rev-parse", "HEAD");
  const tag = spawnSync("git", ["-C", dir, "describe", "--exact-match", "--tags", "--match", "v*", "HEAD"], {
    encoding: "utf8",
  });
  const cargo = fs.readFileSync(path.join(dir, "Cargo.toml"), "utf8");
  const version = cargo.match(/^\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/ms)?.[1] ?? "unknown";
  const release = tag.status === 0 || Boolean(forceRelease);
  return {
    version,
    label: label ?? (release ? version : `main after ${version}`),
    release,
    commit,
    commitDate: git(dir, "show", "-s", "--format=%cs", "HEAD"),
  };
}

function machine() {
  const sh = (cmd, a) => execFileSync(cmd, a, { encoding: "utf8" }).trim();
  let cpu = os.cpus()[0]?.model ?? "unknown";
  let osName = `${os.type()} ${os.release()}`;
  if (process.platform === "darwin") {
    cpu = sh("sysctl", ["-n", "machdep.cpu.brand_string"]);
    osName = `macOS ${sh("sw_vers", ["-productVersion"])}`;
  }
  return { cpu, ramGB: Math.round(os.totalmem() / 2 ** 30), os: osName, cores: os.cpus().length };
}

const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  const mid = s.length >> 1;
  return s.length % 2 ? s[mid] : (s[mid - 1] + s[mid]) / 2;
};
const round = (n) => Math.round(n * 10) / 10;

function runOnce(dir, prefetch) {
  const filter = prefetch ? ["perf_50k"] : ["perf_50k", "--skip", "perf_50k_prefetch"];
  const cmd = [
    "test", "-p", "nomailer-store-sqlite", "--release", "--test", "perf_50k", "--",
    "--ignored", "--nocapture", "--test-threads=1", ...filter,
  ];
  const load = Math.round(os.loadavg()[0] * 100) / 100;
  const started = Date.now();
  const r = spawnSync("cargo", cmd, {
    cwd: dir,
    encoding: "utf8",
    env: { ...process.env, CARGO_INCREMENTAL: "0" },
    maxBuffer: 64 * 2 ** 20,
  });
  return {
    load,
    seconds: Math.round((Date.now() - started) / 1000),
    exit: r.status,
    output: `${r.stdout ?? ""}\n${r.stderr ?? ""}`,
    command: `cargo ${cmd.join(" ")}`,
  };
}

function readResults() {
  if (!fs.existsSync(RESULTS)) return { entries: [] };
  return JSON.parse(fs.readFileSync(RESULTS, "utf8"));
}

function writeResults(entry) {
  const data = readResults();
  const entries = (data.entries ?? []).filter((e) => !entry || e.commit !== entry.commit);
  if (entry) entries.push(entry);
  entries.sort((a, b) => a.commitDate.localeCompare(b.commitDate) || versionCmp(a.version, b.version) || b.release - a.release);
  const out = {
    about:
      "Results of the store benchmark perf_50k (crates/store-sqlite/tests/perf_50k.rs) on synthetic mailboxes, " +
      "written by scripts/perf-record.mjs (D106). Times in milliseconds; each step keeps the median, min and max of the runs.",
    steps: STEPS,
    history: HISTORY.map(([key, name]) => ({ key, name })),
    entries,
  };
  fs.mkdirSync(path.dirname(RESULTS), { recursive: true });
  fs.writeFileSync(RESULTS, `${JSON.stringify(out, null, 2)}\n`);
}

function versionCmp(a, b) {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) - (pb[i] ?? 0);
  return 0;
}

const fmt = (n) => (n === undefined ? "–" : n >= 1000 ? `${(n / 1000).toFixed(1)} s` : `${n} ms`);
const short = (e) => e.commit.slice(0, 7);

function context(e) {
  const m = e.machine;
  return (
    `${e.label} (commit \`${short(e)}\`), measured ${e.measured} on ${m.cpu}, ${m.ramGB} GB, ${m.os}, ` +
    `${e.rustc.split(" (")[0]}; median of ${e.runs} runs, load average at the start of each run ${e.load.join(", ")}.`
  );
}

function updateDoc() {
  const doc = path.join(ROOT, "docs/08-performance.md");
  const data = readResults();
  const ok = data.entries.filter((e) => e.status === "ok");
  const current = ok.at(-1);
  const blocks = {};
  if (current) {
    const rows = Object.entries(STEPS)
      .filter(([k]) => current.steps[k])
      .map(([k, s]) => {
        const r = current.steps[k];
        return `| ${s.name} | ${fmt(r.median)} | ${fmt(r.min)} to ${fmt(r.max)} | ${r.budget ? fmt(r.budget) : "none"} |`;
      });
    blocks.current = [
      context(current),
      "",
      "| Step | Median | Range | Budget |",
      "|---|---|---|---|",
      ...rows,
    ].join("\n");
  }
  blocks.history = [
    `| Version | Date | ${HISTORY.map(([, n]) => n).join(" | ")} |`,
    `|---|---|${HISTORY.map(() => "---").join("|")}|`,
    ...data.entries.map((e) =>
      e.status === "ok"
        ? `| ${e.label} | ${e.commitDate} | ${HISTORY.map(([k]) => fmt(e.steps[k]?.median)).join(" | ")} |`
        : `| ${[e.label, e.commitDate, `skipped: ${e.reason}`, ...HISTORY.slice(1).map(() => "")].join(" | ")} |`,
    ),
  ].join("\n");
  // The first measured commit with the fix of card perf-01 (also in site/src/perf.ts).
  const after = ok.find((e) => e.commit.startsWith("f101a7f"));
  const before = after ? ok.filter((e) => e.release && e.commitDate <= after.commitDate).at(-1) : undefined;
  if (before && after) {
    const rows = Object.entries(STEPS)
      .filter(([k]) => before.steps[k] && after.steps[k])
      .map(([k, s]) => {
        const b = before.steps[k].median;
        const a = after.steps[k].median;
        const change = b > 0 ? Math.round(((a - b) / b) * 100) : 0;
        return `| ${s.name} | ${fmt(b)} | ${fmt(a)} | ${change > 0 ? "+" : ""}${change} % |`;
      });
    blocks.perf01 = [
      `| Step | ${before.label} | ${after.label} | Change |`,
      "|---|---|---|---|",
      ...rows,
    ].join("\n");
  }
  let text = fs.readFileSync(doc, "utf8");
  for (const [name, body] of Object.entries(blocks)) {
    const re = new RegExp(`(<!-- perf:${name} -->)[\\s\\S]*?(<!-- /perf:${name} -->)`);
    text = text.replace(re, `$1\n${body}\n$2`);
  }
  fs.writeFileSync(doc, text);
}

function main() {
  const opt = args(process.argv.slice(2));
  if (opt.parse) {
    for (const [k, v] of Object.entries(parse(fs.readFileSync(opt.parse, "utf8")))) {
      console.log(`${k}\t${v.ms}${v.budget ? `\t(budget ${v.budget})` : ""}`);
    }
    return;
  }
  if (opt.remove) {
    const data = readResults();
    const keep = data.entries.filter((e) => !e.commit.startsWith(opt.remove));
    console.log(`removed ${data.entries.length - keep.length} entries`);
    fs.writeFileSync(RESULTS, `${JSON.stringify({ ...data, entries: keep }, null, 2)}\n`);
    return;
  }
  if (opt.updateDoc) {
    updateDoc();
    return;
  }
  if (opt.namesOnly) {
    writeResults(null);
    return;
  }
  const who = describe(opt.dir, opt.label, opt.release);
  const base = {
    ...who,
    measured: new Date().toISOString().slice(0, 10),
    machine: machine(),
    rustc: execFileSync("rustc", ["--version"], { cwd: opt.dir, encoding: "utf8" }).trim(),
  };
  if (opt.skipped) {
    writeResults({ ...base, status: "skipped", reason: opt.skipped, steps: {} });
    console.log(`${who.label}: recorded as skipped`);
    return;
  }
  const runs = [];
  for (let i = 1; i <= opt.runs; i++) {
    const r = runOnce(opt.dir, opt.prefetch);
    if (opt.logDir) {
      fs.mkdirSync(opt.logDir, { recursive: true });
      fs.writeFileSync(path.join(opt.logDir, `${who.version}-${who.commit.slice(0, 7)}-run${i}.log`), r.output);
    }
    const steps = parse(r.output);
    console.log(`run ${i}/${opt.runs}: exit ${r.exit}, ${Object.keys(steps).length} steps, ${r.seconds} s, load ${r.load}`);
    if (Object.keys(steps).length === 0) {
      throw new Error(`run ${i} printed no PERF lines (exit ${r.exit}); nothing recorded`);
    }
    runs.push({ ...r, steps });
  }
  const keys = [...new Set(runs.flatMap((r) => Object.keys(r.steps)))];
  const steps = {};
  for (const key of keys) {
    const seen = runs.map((r) => r.steps[key]).filter(Boolean);
    const ms = seen.map((s) => s.ms);
    steps[key] = {
      label: seen[0].label,
      median: round(median(ms)),
      min: round(Math.min(...ms)),
      max: round(Math.max(...ms)),
      ...(seen[0].budget ? { budget: seen[0].budget } : {}),
      ...(seen.length < runs.length ? { runs: seen.length } : {}),
    };
  }
  const overBudget = Object.entries(steps)
    .filter(([, s]) => s.budget && s.median > s.budget)
    .map(([k]) => k);
  writeResults({
    ...base,
    status: "ok",
    command: runs[0].command,
    runs: runs.length,
    load: runs.map((r) => r.load),
    // The benchmark exits non-zero when a step misses its budget in any run.
    exits: runs.map((r) => r.exit),
    ...(overBudget.length ? { overBudget } : {}),
    steps,
  });
  for (const key of Object.keys(STEPS)) {
    if (steps[key]) console.log(`${key}\t${steps[key].median}\t[${steps[key].min}, ${steps[key].max}]`);
  }
}

main();
