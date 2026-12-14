#!/usr/bin/env node
// Measures one mail app from outside, for the comparison with other mail apps
// (D107, D108; cards perf-05, perf-06), and records the result in docs/performance/comparison.json.
// macOS only. It never drives the app and never reads its data: it reads directory
// sizes (`du`), process counters (scripts/compare-procinfo.c), network counters
// (`nettop`) and the version in the app bundle's Info.plist.
//
//   node scripts/compare-apps.mjs measure --app <name> --bundle <App.app>
//        (--data <dir> | --new-folder-in <dir> | --no-data) --offline <text> [--offline-short <text>]
//        [--start connection|data|network] [--started-at <ISO time>] [--port 993] [--no-process]
//        [--quiet 60] [--max-sync <s>] [--samples 3] [--sample-gap 60] [--idle 600]
//        [--settle <s>] [--user-idle <s>] [--note <text>] [--dry-run]
//   node scripts/compare-apps.mjs annotate --app <name> [--offline <text>] [--offline-short <text>] [--note <text>]
//   node scripts/compare-apps.mjs app-size --bundle <App.app>
//   node scripts/compare-apps.mjs --update-doc
//
// Start the measurement before the account is added; it waits for the app.
// 1. First sync: from the start signal to the last change before the account's
//    data on disk and the network traffic of the app's processes both stay still
//    for --quiet seconds. The start signal is the app's first TCP connection to
//    --port (`--start connection`, the default), or the first change of the data
//    (`--start data`), or, with --new-folder-in, the folder appearing. Measured once.
// 2. Memory: physical footprint summed over the app's processes (the app and every
//    process macOS holds it responsible for, such as WebKit's helpers), --samples
//    samples --sample-gap seconds apart; the median is kept.
// 3. Idle processor use: processor time of the same processes over --idle seconds,
//    as a percentage of one core. With --settle <s>, a first window starts right
//    after the sync and is recorded apart (idleCpuAfterSync); the recorded window
//    then starts once the data and the network have also been still for <s>
//    seconds, so that work the app does in the background after the first sync
//    (such as downloading message bodies) has ended. With --user-idle <s>, memory
//    samples and the recorded window are taken only while the app is the front
//    app and nobody has used the keyboard or mouse for <s> seconds; a window in
//    which that stops holding is dropped and taken again later. With --max-sync,
//    the wait for the background work ends at that time too.
// 4. Disk: the size of --data (or of the new folder) at the end.
// 5. App size: the size of the bundle.
// `annotate` changes only the text of a recorded entry (what the app keeps offline,
// a note), for example once the app's documentation has been checked; no number.
// --no-process skips 2 and 3 and uses the data on disk alone for 1, for an app whose
// process also serves other accounts. --new-folder-in <dir> watches <dir>/* (one
// level of wildcard: `~/Library/Mail/V*`) for a folder that was not there when the
// measurement started, and measures only that folder; nothing in it is opened.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const resultsFile = path.join(root, "docs/performance/comparison.json");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (cmd, a) => execFileSync(cmd, a, { encoding: "utf8", maxBuffer: 64 << 20 }).trim();
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);

function parseArgs(argv) {
  const a = { cmd: argv[0], start: "connection", port: 993, quiet: 60, samples: 3, sampleGap: 60, idle: 600, process: true };
  const take = { "--app": "app", "--bundle": "bundle", "--data": "data", "--new-folder-in": "newFolderIn",
    "--offline": "offline", "--offline-short": "offlineShort", "--start": "start", "--port": "port", "--quiet": "quiet", "--samples": "samples",
    "--sample-gap": "sampleGap", "--idle": "idle", "--note": "note", "--started-at": "startedAt", "--max-sync": "maxSync", "--settle": "settle", "--user-idle": "userIdle" };
  for (let i = 1; i < argv.length; i++) {
    const k = argv[i];
    if (k === "--no-process") a.process = false;
    else if (k === "--dry-run") a.dryRun = true;
    else if (k === "--no-data") a.noData = true;
    else if (take[k]) a[take[k]] = argv[++i];
    else throw new Error(`unknown argument ${k}`);
  }
  for (const k of ["port", "quiet", "samples", "sampleGap", "idle"]) a[k] = Number(a[k]);
  if (a.maxSync !== undefined) a.maxSync = Number(a.maxSync);
  if (a.settle !== undefined) a.settle = Number(a.settle);
  if (a.userIdle !== undefined) a.userIdle = Number(a.userIdle);
  return a;
}

// ---- system readings --------------------------------------------------------

let procinfoBin;
function procinfo() {
  if (!procinfoBin) {
    procinfoBin = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "compare-apps-")), "procinfo");
    sh("cc", ["-O", "-o", procinfoBin, path.join(root, "scripts/compare-procinfo.c")]);
  }
  return sh(procinfoBin, [])
    .split("\n")
    .map((l) => l.split("\t"))
    .map(([pid, owner, fp, cpu, name, exe]) => ({ pid: +pid, owner: +owner, footprint: +fp, cpuNs: +cpu, name, exe: exe ?? "" }));
}

/** The app's main process: the bundle's executable (the oldest, if several). */
function mainPid(bundle) {
  const exe = path.join(bundle, "Contents/MacOS", plist(bundle, "CFBundleExecutable"));
  const r = spawnSync("ps", ["-axo", "pid=,comm="], { encoding: "utf8", maxBuffer: 64 << 20 });
  const pids = r.stdout
    .split("\n")
    .map((l) => /^\s*(\d+) (.*)$/.exec(l))
    .filter((m) => m && path.resolve(m[2]) === exe)
    .map((m) => Number(m[1]));
  return pids.length ? Math.min(...pids) : null;
}

/**
 * The processes macOS holds the app responsible for, as Activity Monitor groups
 * them: the main one and every process whose responsible pid is the app's. Each
 * is marked `own` when it belongs to the app itself: its executable lies inside the
 * app's bundle, or it is one of WebKit's services (WebContent, Networking, GPU)
 * that the app's web views start. Shared system services the app merely asked for,
 * such as the Metal shader compiler, are not `own` (D107).
 */
function tree(pid, bundle) {
  const inBundle = fs.realpathSync(bundle) + "/";
  return procinfo()
    .filter((p) => p.pid === pid || p.owner === pid)
    .map((p) => ({ ...p, own: p.pid === pid || p.exe.startsWith(inBundle) || /\/WebKit\.framework\//.test(p.exe) }));
}

const sum = (ps, key) => ps.reduce((s, p) => s + p[key], 0);

function plist(bundle, key) {
  return sh("plutil", ["-extract", key, "raw", "-o", "-", path.join(bundle, "Contents/Info.plist")]);
}

function duBytes(dir) {
  if (!fs.existsSync(dir)) return 0;
  // -k: kilobytes allocated on disk; -x: stay on this file system.
  const r = spawnSync("du", ["-skx", dir], { encoding: "utf8" });
  return Number(r.stdout.split("\t")[0] || 0) * 1024;
}

/** Bytes in and out so far, summed over the given processes. */
function netBytes(pids) {
  const want = new Set(pids);
  const r = spawnSync("nettop", ["-P", "-L", "1", "-x", "-J", "bytes_in,bytes_out"], { encoding: "utf8" });
  let total = 0;
  for (const line of r.stdout.split("\n")) {
    const m = /^(.*)\.(\d+),(\d+),(\d+),/.exec(line);
    if (m && want.has(Number(m[2]))) total += Number(m[3]) + Number(m[4]);
  }
  return total;
}

/** Whether any of the processes has a TCP connection to the port. */
/** Seconds since the last keyboard or mouse input. */
function userIdleSeconds() {
  const m = /"HIDIdleTime" = (\d+)/.exec(sh("ioreg", ["-c", "IOHIDSystem", "-d", "4"]));
  return m ? Number(m[1]) / 1e9 : 0;
}
/** The pid of the front app. */
function frontPid() {
  const asn = sh("lsappinfo", ["front"]);
  const m = /pid = (\d+)/.exec(sh("lsappinfo", ["info", "-only", "pid", asn]));
  return m ? Number(m[1]) : null;
}
function hasConnection(pids, port) {
  for (const pid of pids) {
    const r = spawnSync("nettop", ["-m", "tcp", "-L", "1", "-n", "-x", "-p", String(pid)], { encoding: "utf8" });
    if (new RegExp(`<->[^,]*[:.]${port},`).test(r.stdout)) return true;
  }
  return false;
}

function listDirs(pattern) {
  // One wildcard level: "<base>/V*" lists the folders of every match.
  const base = path.dirname(pattern);
  const re = new RegExp(`^${path.basename(pattern).replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
  const out = [];
  if (!fs.existsSync(base)) return out;
  for (const d of fs.readdirSync(base)) {
    if (!re.test(d)) continue;
    const full = path.join(base, d);
    if (!fs.statSync(full).isDirectory()) continue;
    for (const e of fs.readdirSync(full, { withFileTypes: true })) if (e.isDirectory()) out.push(path.join(full, e.name));
  }
  return out;
}

function machine() {
  return {
    cpu: sh("sysctl", ["-n", "machdep.cpu.brand_string"]),
    ramGB: Math.round(os.totalmem() / 2 ** 30),
    os: `macOS ${sh("sw_vers", ["-productVersion"])}`,
    cores: os.cpus().length,
  };
}

const load = () => Math.round(os.loadavg()[0] * 100) / 100;
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const mib = (b) => Math.round((b / 1048576) * 10) / 10;

// ---- measurement -------------------------------------------------------------

async function measure(a) {
  if (!a.app || !a.bundle || !a.offline || (!a.data && !a.newFolderIn && !a.noData)) {
    throw new Error("measure needs --app, --bundle, --offline and --data, --new-folder-in or --no-data");
  }
  const bundle = path.resolve(a.bundle);
  const version = plist(bundle, "CFBundleShortVersionString");
  const build = spawnSync("plutil", ["-extract", "CFBundleVersion", "raw", "-o", "-", path.join(bundle, "Contents/Info.plist")], { encoding: "utf8" }).stdout.trim();
  const appBytes = duBytes(bundle);
  log(`${a.app} ${version} (${build}); app ${mib(appBytes)} MiB; load ${load()}`);
  const loads = [load()];

  // Wait for the app.
  let pid = null;
  if (a.process) {
    while (!(pid = mainPid(bundle))) await sleep(1000);
    log(`app running (pid ${pid}); waiting for the account`);
  }

  // Start signal.
  let dataDir = a.data ? path.resolve(a.data) : null;
  let t0;
  if (a.newFolderIn) {
    const before = new Set(listDirs(a.newFolderIn));
    log(`${before.size} folders there before; waiting for a new one`);
    for (;;) {
      const fresh = listDirs(a.newFolderIn).filter((d) => !before.has(d));
      if (fresh.length > 1) throw new Error(`${fresh.length} new folders appeared; cannot tell which is the account's`);
      if (fresh.length === 1) {
        t0 = Date.now();
        dataDir = fresh[0];
        break;
      }
      await sleep(1000);
    }
    log("new folder found; sync started");
  } else if (a.start === "network") {
    // For an app that may sync through its maker's service rather than IMAP: wait
    // until the app's network has been still for 30 s (the account not added yet),
    // then start at the first 2 s sample that moves more than 256 KB.
    const pids = () => tree(pid, bundle).map((p) => p.pid);
    let prev = netBytes(pids());
    let still = Date.now();
    while (Date.now() - still < 30000) {
      await sleep(2000);
      const n = netBytes(pids());
      if (n - prev > 16 * 1024) still = Date.now();
      prev = n;
    }
    log("network still for 30 s; waiting for the account");
    for (;;) {
      await sleep(2000);
      const n = netBytes(pids());
      if (n - prev > 256 * 1024) break;
      prev = n;
    }
    t0 = Date.now();
    log("network traffic started; sync started");
  } else if (a.start === "data") {
    const s0 = duBytes(dataDir);
    while (Math.abs(duBytes(dataDir) - s0) < 64 * 1024) await sleep(1000);
    t0 = Date.now();
    log("data changed; sync started");
  } else {
    while (!hasConnection(tree(pid, bundle).map((p) => p.pid), a.port)) await sleep(500);
    t0 = Date.now();
    log(`first connection to port ${a.port}; sync started`);
  }

  // --started-at replaces the start signal by a time seen otherwise (an ISO time),
  // for a run restarted while the sync was already under way.
  if (a.startedAt) {
    t0 = Date.parse(a.startedAt);
    if (Number.isNaN(t0)) throw new Error("--started-at needs an ISO time");
    log(`start set to ${new Date(t0).toISOString()}`);
  }

  // End: data and network both still for --quiet seconds, or --max-sync seconds
  // after the start, when the sync is recorded as not finished.
  let lastChange = Date.now();
  let lastSize = dataDir ? duBytes(dataDir) : 0;
  let lastNet = a.process ? netBytes(tree(pid, bundle).map((p) => p.pid)) : 0;
  let lastLog = 0;
  let unfinished = null;
  for (;;) {
    await sleep(2000);
    const size = dataDir ? duBytes(dataDir) : 0;
    const net = a.process ? netBytes(tree(pid, bundle).map((p) => p.pid)) : 0;
    // Keep-alives (IDLE, NOOP) move a few hundred bytes; 16 KB a sample is activity.
    if (Math.abs(size - lastSize) > 0 || net - lastNet > 16 * 1024) lastChange = Date.now();
    lastSize = size;
    lastNet = net;
    if (Date.now() - lastLog > 30000) {
      log(`data ${mib(size)} MiB, network ${mib(net)} MiB, still for ${Math.round((Date.now() - lastChange) / 1000)} s`);
      lastLog = Date.now();
    }
    if (Date.now() - lastChange >= a.quiet * 1000) break;
    if (a.maxSync && Date.now() - t0 >= a.maxSync * 1000) {
      unfinished = { afterSeconds: Math.round((Date.now() - t0) / 1000), networkMiB: mib(net) };
      break;
    }
  }
  const syncSeconds = unfinished ? null : Math.round((lastChange - t0) / 100) / 10;
  log(unfinished ? `first sync not finished after ${unfinished.afterSeconds} s (${unfinished.networkMiB} MiB moved)` : `first sync ${syncSeconds} s`);
  loads.push(load());

  // Memory, then idle processor use.
  let memory = null;
  let idle = null;
  let idleAfterSync = null;
  let settledAfter = null;
  let backgroundUnfinished = false;
  if (a.process) {
    // Watches the data and the network every 2 s while it waits, for --settle.
    // Returns false as soon as the machine stops being calm when `strict`.
    const calm = () => !a.userIdle || (frontPid() === pid && userIdleSeconds() >= a.userIdle);
    let calmThroughout = true;
    const watch = async (ms, strict = false) => {
      const until = Date.now() + ms;
      while (Date.now() < until) {
        await sleep(Math.min(2000, until - Date.now()));
        const size = dataDir ? duBytes(dataDir) : 0;
        const net = netBytes(tree(pid, bundle).map((p) => p.pid));
        if (Math.abs(size - lastSize) > 0 || net - lastNet > 16 * 1024) lastChange = Date.now();
        lastSize = size;
        lastNet = net;
        if (a.userIdle && !calm()) {
          calmThroughout = false;
          if (strict) return false;
        }
      }
      return true;
    };
    const waitCalm = async () => {
      let since = Date.now();
      while (!calm()) {
        await watch(2000);
        if (Date.now() - since > 600000) {
          log("waiting for the app in front and no input");
          since = Date.now();
        }
      }
    };
    let dropped = 0;
    const own = [];
    const grouped = [];
    let ps = [];
    for (let i = 0; i < a.samples; i++) {
      if (i) await watch(a.sampleGap * 1000);
      await waitCalm();
      ps = tree(pid, bundle);
      own.push(sum(ps.filter((p) => p.own), "footprint"));
      grouped.push(sum(ps, "footprint"));
      log(`memory sample ${i + 1}: ${mib(own.at(-1))} MiB in ${ps.filter((p) => p.own).length} own processes, ${mib(grouped.at(-1))} MiB in ${ps.length} grouped`);
    }
    memory = {
      medianMiB: mib(median(own)),
      samplesMiB: own.map(mib),
      processes: ps.filter((p) => p.own).map((p) => p.name),
      activityMonitor: { medianMiB: mib(median(grouped)), samplesMiB: grouped.map(mib), processes: ps.map((p) => p.name) },
    };
    loads.push(load());
    const window = async (strict) => {
      const cpu0 = new Map(tree(pid, bundle).map((p) => [p.pid, p.cpuNs]));
      const w0 = Date.now();
      calmThroughout = true;
      if (!(await watch(a.idle * 1000, strict))) {
        dropped++;
        log(`window dropped after ${Math.round((Date.now() - w0) / 1000)} s: the app left the front or the machine was used`);
        return null;
      }
      const end = tree(pid, bundle);
      const wall = (Date.now() - w0) * 1e6;
      const used = (list) => list.reduce((s, p) => s + p.cpuNs - (cpu0.get(p.pid) ?? 0), 0);
      const pct = (ns) => Math.round((ns / wall) * 10000) / 100;
      const w = { percentOfOneCore: pct(used(end.filter((p) => p.own))), activityMonitorPercent: pct(used(end)), seconds: Math.round(wall / 1e9) };
      if (a.userIdle) w.calmThroughout = calmThroughout;
      log(`processor use ${w.percentOfOneCore} % of one core over ${w.seconds} s (${w.activityMonitorPercent} % grouped)`);
      return w;
    };
    if (a.settle) {
      log("processor use right after the sync");
      idleAfterSync = await window(false);
      loads.push(load());
      lastLog = 0;
      while (Date.now() - lastChange < a.settle * 1000) {
        if (a.maxSync && Date.now() - t0 >= a.maxSync * 1000) {
          backgroundUnfinished = true;
          log("background work not finished at --max-sync");
          break;
        }
        await watch(2000);
        if (Date.now() - lastLog > 300000) {
          log(`waiting for the background work: still for ${Math.round((Date.now() - lastChange) / 1000)} s`);
          lastLog = Date.now();
        }
      }
      settledAfter = Math.round((Date.now() - t0) / 1000);
      log(`background work ${backgroundUnfinished ? "not finished" : `ended (still for ${a.settle} s)`}, ${settledAfter} s after the start`);
      loads.push(load());
    }
    for (;;) {
      await waitCalm();
      idle = await window(Boolean(a.userIdle));
      if (idle) break;
    }
    if (a.userIdle) idle.droppedWindows = dropped;
    loads.push(load());
  }

  const diskBytes = dataDir ? duBytes(dataDir) : null;
  log(`data on disk ${diskBytes === null ? "not measured" : `${mib(diskBytes)} MiB`}`);
  const entry = {
    app: a.app,
    version,
    build,
    offline: a.offline,
    ...(a.offlineShort ? { offlineShort: a.offlineShort } : {}),
    measured: new Date().toISOString().slice(0, 10),
    machine: machine(),
    load: loads,
    metrics: {
      firstSyncSeconds: syncSeconds,
      ...(unfinished ? { firstSyncUnfinished: unfinished } : {}),
      firstSyncRuns: 1,
      memory,
      idleCpu: idle,
      ...(idleAfterSync ? { idleCpuAfterSync: idleAfterSync } : {}),
      diskMiB: diskBytes === null ? null : mib(diskBytes),
      appMiB: mib(appBytes),
    },
    method: {
      start: a.newFolderIn ? "new data folder" : a.start === "data" ? "first change of the data" : a.start === "network" ? "first network traffic of over 256 KB in 2 s after 30 s still" : `first connection to port ${a.port}`,
      quietSeconds: a.quiet,
      ...(a.settle ? { idleAfterStillSeconds: a.settle, idleStartedAfterSeconds: settledAfter, ...(backgroundUnfinished ? { backgroundUnfinished: true } : {}) } : {}),
      ...(a.userIdle ? { calm: `app in front and no keyboard or mouse input for ${a.userIdle} s, for the memory samples and the whole idle window` } : {}),
      endSignal: !dataDir ? "network still" : a.process ? "data and network still" : "data still",
      memory: a.process ? "physical footprint of the app's own processes (its bundle and WebKit services); activityMonitor: every process macOS holds it responsible for" : "not measured",
    },
    ...(a.note ? { note: a.note } : {}),
  };
  if (a.dryRun) {
    console.log(JSON.stringify(entry, null, 2));
    return;
  }
  record(entry);
}

function record(entry) {
  const data = fs.existsSync(resultsFile)
    ? JSON.parse(fs.readFileSync(resultsFile, "utf8"))
    : { about: "Comparison with other mail apps (D107, D108). Written by scripts/compare-apps.mjs and scripts/compare-mailbox.mjs; do not edit by hand.", mailbox: null, entries: [] };
  data.entries = data.entries.filter((e) => e.app !== entry.app);
  data.entries.push(entry);
  fs.writeFileSync(resultsFile, `${JSON.stringify(data, null, 2)}\n`);
  log(`recorded ${entry.app} in ${path.relative(root, resultsFile)}`);
}

/** The Activity Monitor grouping of an entry, for the notes under the table. */
function groupedNote(e) {
  const g = e.metrics.memory?.activityMonitor;
  if (!g) return "";
  const cpu = e.metrics.idleCpu?.activityMonitorPercent;
  return `With every process macOS holds it responsible for, as Activity Monitor groups them: ${g.medianMiB.toLocaleString("en-US")} MiB${cpu === undefined ? "" : ` and ${cpu} % idle`}.`;
}

/** The table between the compare: markers of docs/08-performance.md. */
function updateDoc() {
  const docFile = path.join(root, "docs/08-performance.md");
  const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
  const order = ["NoMailer", "Apple Mail", "Thunderbird", "Outlook for Mac"];
  const entries = [...data.entries].sort((x, y) => order.indexOf(x.app) - order.indexOf(y.app));
  const num = (n, unit) => (n === null || n === undefined ? "not measured" : `${n.toLocaleString("en-US")} ${unit}`);
  const rows = entries.map((e) => {
    const m = e.metrics;
    return `| ${e.app} ${e.version} | ${e.offlineShort ?? e.offline} | ${m.firstSyncUnfinished ? `not finished after ${(m.firstSyncUnfinished.afterSeconds / 3600).toFixed(1)} h` : num(m.firstSyncSeconds, "s")}${m.firstSyncFlag ? ` (${m.firstSyncFlag})` : ""} | ${num(m.memory?.medianMiB, "MiB")} | ${m.idleCpu?.percentOfOneCore != null ? `${m.idleCpu.percentOfOneCore} %` : "not measured"} | ${num(m.diskMiB, "MiB")} | ${num(m.appMiB, "MiB")} |`;
  });
  const mb = data.mailbox;
  const lines = [
    mb
      ? `Mailbox: a test mailbox holding ${(mb.serverMessages ?? mb.messages).toLocaleString("en-US")} messages in all: ${mb.messages.toLocaleString("en-US")} synthetic ones added for the comparison in the Inbox and ${mb.folders.length - 1} other folders (${mb.withAttachment} with an attachment, ${mb.sizeMiB.toLocaleString("en-US")} MiB) and the rest held before the seeding.`
      : "",
    entries[0]
      ? `Measured ${[...new Set(entries.map((e) => e.measured))].join(", ")} on ${entries[0].machine.cpu}, ${entries[0].machine.ramGB} GB of memory, ${entries[0].machine.os}.`
      : "",
    "",
    "| App | Kept offline by default | First sync (one run) | Memory after sync (median of 3) | Idle processor use (10 min, one core) | Data on disk | App size |",
    "|---|---|---|---|---|---|---|",
    ...rows,
  ].filter((l, i) => l !== "" || i === 2);
  const notes = entries
    .map((e) => [e.app, e.offlineShort ? `Keeps offline: ${e.offline}.` : "", groupedNote(e), e.note].filter(Boolean))
    .filter((n) => n.length > 1)
    .map(([app, ...text]) => `- ${app}: ${text.join(" ")}`);
  const block =
    entries.length === 0
      ? "No results are recorded yet."
      : [...lines, ...(notes.length ? ["", ...notes] : [])].join("\n");
  const doc = fs.readFileSync(docFile, "utf8");
  const re = /(<!-- compare:results -->\n)[\s\S]*?(\n<!-- \/compare:results -->)/;
  if (!re.test(doc)) throw new Error("compare:results markers not found");
  fs.writeFileSync(docFile, doc.replace(re, `$1${block}$2`));
  log("updated docs/08-performance.md");
}

if (process.argv[2] === "--update-doc") {
  updateDoc();
  process.exit(0);
}
const a = parseArgs(process.argv.slice(2));
const commands = {
  measure: () => measure(a),
  annotate: async () => {
    const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
    const e = data.entries.find((x) => x.app === a.app);
    if (!e) throw new Error(`no entry for ${a.app}`);
    if (a.offline) e.offline = a.offline;
    if (a.offlineShort) e.offlineShort = a.offlineShort;
    if (a.note) e.note = a.note;
    fs.writeFileSync(resultsFile, `${JSON.stringify(data, null, 2)}\n`);
  },
  "app-size": async () => console.log(`${mib(duBytes(path.resolve(a.bundle)))} MiB`),
};
if (!commands[a.cmd]) {
  console.error("usage: compare-apps.mjs measure|annotate|app-size [options]");
  process.exit(2);
}
commands[a.cmd]().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
