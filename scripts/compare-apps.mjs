#!/usr/bin/env node
// Measures one mail app from outside, for the comparison with other mail apps
// (D107, D108; cards perf-05, perf-06), and records the result in docs/performance/comparison.json.
// macOS only. It never drives the app and never reads its data: it reads directory
// sizes (`du`), process counters (scripts/compare-procinfo.c), network counters
// (`nettop`) and the version in the app bundle's Info.plist.
//
//   node scripts/compare-apps.mjs measure --app <name> --round JMAP|IMAP [--variant <text>] --bundle <App.app>
//        (--data <dir> [--data <dir>] | --new-folder-in <dir> | --no-data) --offline <text> [--offline-short <text>]
//        [--start connection|quiet|data|network] [--server-env <VAR>] [--port 993] [--started-at <ISO time>]
//        [--run <n>] [--sync-only | --idle-only] [--no-process] [--quiet 60] [--max-sync <s>] [--samples 3]
//        [--sample-gap 60] [--idle 600] [--idle-windows 3] [--settle <s>] [--user-idle <s>]
//        [--note <text>] [--dry-run]
//   node scripts/compare-apps.mjs annotate --app <name> --round JMAP|IMAP [--variant <text>]
//        [--offline <text>] [--offline-short <text>] [--note <text>] [--run <n> --exclude-sync <reason>]
//   node scripts/compare-apps.mjs steady --app <name> --round JMAP|IMAP [--variant <text>] --bundle <App.app>
//        --data <dir> [--data <dir>] --learns <text> [--server-env <VAR>] [--run <n>] [--skip <parts>]
//        [--settle <s>] [--idle-traffic <s>] [--messages 10] [--interval 300] [--wait <s>] [--open-hours 4]
//        [--synced-at <ISO time>] [--samples 3] [--sample-gap 60] [--idle 600] [--idle-windows 3]
//        [--note <text>] [--dry-run]
//   node scripts/compare-apps.mjs app-size --bundle <App.app>
//   node scripts/compare-apps.mjs --update-doc
//
// An entry is one row of the results: an app in a round (JMAP or IMAP, D108), with an
// optional variant label for a second row of the same app (such as NoMailer keeping
// every message offline). Each `measure` is one run of the first sync with a fresh
// profile and is added to the entry's runs (--run <n> replaces run n instead); the
// entry's first sync is the median of its runs, with the minimum and maximum. D108
// asks for three. Memory, idle processor use and disk come from the last run measured
// without --sync-only, which skips them. `annotate --run <n> --exclude-sync <reason>`
// keeps run n with the reason but leaves its first sync and bytes out of the median,
// for a run whose sync was not measured as the row describes.
// `measure --idle-only` takes only memory, idle processor use and disk, on an app
// already running whose first sync is over, and records them on the entry without
// adding a run, for a full run whose idle windows were stopped part way.
// An entry with `"unpublished": true` (set by hand in the JSON file) is kept with its
// runs but left out of the tables --update-doc writes and of the website's table:
// a row the maintainers have not decided to publish yet. A later run keeps the flag.
//
// `steady` takes the measurements of D110 on an app that is open, has finished its first
// sync and is left untouched (card perf-10), in one run of about 4.6 hours that is
// recorded on the app's entry as one steady-use run (three are asked for):
//   a. settle: wait until the app's data and network have been still for --settle seconds;
//   b. idle traffic: the bytes the app's processes sent and received over --idle-traffic
//      seconds (default one hour), with no new mail, from the same `nettop -P` as the
//      first sync; the changes of the data folder in that hour are counted too, which says
//      how noisy "the first change of the data" is for this app;
//   c. new mail: --messages synthetic messages (scripts/compare-steady-mail.mjs) from a
//      second test account to the measured one, one every --interval seconds; for each, the
//      time from the end of the submission to the first change of the app's data folder
//      after it (the modification times of the files in the folders given with --data,
//      looked at every --poll-ms, default 200 ms, and dated to the write itself; nothing in
//      them is opened); a message with no change within --wait seconds is recorded as missed;
//   d. after hours: once the app has been open --open-hours hours since its first sync
//      (--synced-at, default: when this run starts), memory (--samples samples
//      --sample-gap seconds apart) and idle processor use (--idle-windows windows of
//      --idle seconds), taken as for the first sync's row, with the messages of (c)
//      received meanwhile;
//   the probe messages are deleted at the end, also after a failure. --skip takes a comma
//   list of `idle-traffic`, `new-mail`, `after-hours`. --learns says how the app learns of
//   new mail, from its settings or documentation (push, or a polling interval): required.
//   The run is void (nothing recorded) if the app's main process is not the one the run
//   began with. The script holds a `caffeinate -i` for its lifetime so that the Mac does
//   not sleep in the night; it changes no system setting. --dry-run prints the run and
//   records nothing (for trials, which are never published); a run needs the app's entry,
//   of the same version and build, to exist already (from `measure`).
//
// Start the measurement before the account is added; it waits for the app.
// 1. First sync: from the start signal to the last change before the account's
//    data on disk and the network traffic of the app's processes both stay still
//    for --quiet seconds. The start signal is the app's first TCP connection to
//    --port (`--start connection`, the default), or the first change of the data
//    (`--start data`), or, with --new-folder-in, the folder appearing. For an app
//    that connects to the server before an account is added, `--start quiet` waits
//    until the app has held no connection to it for 60 s, prints that the account
//    can be added, and starts at the next new connection; what was seen before is
//    recorded with the run. With
//    --server-env <VAR>, only a connection to an address of the test server counts:
//    VAR names an environment variable holding the server's URL or host name, which
//    is resolved when the run starts; neither it nor its addresses are printed or
//    recorded. Without it, a connection to the port anywhere counts, which on 443
//    includes every HTTPS connection of the app. The bytes the app's processes
//    received from the network from the start signal to the end of the sync are
//    recorded with it (one `nettop -P` running throughout, whose counts keep what
//    closed connections moved, summed over the app's processes; needs python3).
// 2. Memory: physical footprint summed over the app's processes (the app and every
//    process macOS holds it responsible for, such as WebKit's helpers), --samples
//    samples --sample-gap seconds apart; the median is kept.
// 3. Idle processor use: processor time of the same processes over --idle seconds,
//    as a percentage of one core, in --idle-windows windows one after the other; the
//    median is kept. With --settle <s>, a first window starts right
//    after the sync and is recorded apart (idleCpuAfterSync); the recorded window
//    then starts once the data and the network have also been still for <s>
//    seconds, so that work the app does in the background after the first sync
//    (such as downloading message bodies) has ended. With --user-idle <s>, memory
//    samples and the recorded window are taken only while the app is the front
//    app and nobody has used the keyboard or mouse for <s> seconds; a window in
//    which that stops holding is dropped and taken again later. With --max-sync,
//    the wait for the background work ends at that time too. --settle and the
//    calm conditions apply before the first window only; later windows follow it.
// 4. Disk: the size of --data (or of the new folder) at the end.
// 5. App size: the size of the bundle.
// `annotate` changes only the text of a recorded entry (what the app keeps offline,
// a note), for example once the app's documentation has been checked; no number.
// --no-process skips 2 and 3 and uses the data on disk alone for 1, for an app whose
// process also serves other accounts. --new-folder-in <dir> watches <dir>/* (one
// level of wildcard: `~/Library/Mail/V*`) for a folder that was not there when the
// measurement started, and measures only that folder; nothing in it is opened.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import dns from "node:dns/promises";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Jmap, cleanProbes, sendProbe } from "./compare-steady-mail.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const resultsFile = path.join(root, "docs/performance/comparison.json");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (cmd, a) => execFileSync(cmd, a, { encoding: "utf8", maxBuffer: 64 << 20 }).trim();
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);

function parseArgs(argv) {
  const a = { cmd: argv[0], start: "connection", port: 993, quiet: 60, samples: 3, sampleGap: 60, idle: 600, idleWindows: 3, process: true,
    idleTraffic: 3600, messages: 10, interval: 300, openHours: 4, pollMs: 200 };
  const take = { "--app": "app", "--bundle": "bundle", "--data": "data", "--new-folder-in": "newFolderIn",
    "--offline": "offline", "--offline-short": "offlineShort", "--start": "start", "--port": "port", "--quiet": "quiet", "--samples": "samples",
    "--sample-gap": "sampleGap", "--idle": "idle", "--note": "note", "--started-at": "startedAt", "--max-sync": "maxSync", "--settle": "settle", "--user-idle": "userIdle",
    "--round": "round", "--exclude-sync": "excludeSync", "--variant": "variant", "--server-env": "serverEnv", "--run": "run", "--idle-windows": "idleWindows",
    "--learns": "learns", "--skip": "skip", "--idle-traffic": "idleTraffic", "--messages": "messages", "--interval": "interval",
    "--wait": "wait", "--poll-ms": "pollMs", "--open-hours": "openHours", "--synced-at": "syncedAt" };
  for (let i = 1; i < argv.length; i++) {
    const k = argv[i];
    if (k === "--no-process") a.process = false;
    else if (k === "--dry-run") a.dryRun = true;
    else if (k === "--no-data") a.noData = true;
    else if (k === "--sync-only") a.syncOnly = true;
    else if (k === "--idle-only") a.idleOnly = true;
    else if (k === "--data") (a.data ??= []).push(argv[++i]);
    else if (take[k]) a[take[k]] = argv[++i];
    else throw new Error(`unknown argument ${k}`);
  }
  for (const k of ["port", "quiet", "samples", "sampleGap", "idle", "idleWindows"]) a[k] = Number(a[k]);
  if (a.run !== undefined) a.run = Number(a.run);
  if (a.round !== undefined && !["JMAP", "IMAP"].includes(a.round)) throw new Error("--round must be JMAP or IMAP");
  if (a.maxSync !== undefined) a.maxSync = Number(a.maxSync);
  if (a.settle !== undefined) a.settle = Number(a.settle);
  if (a.userIdle !== undefined) a.userIdle = Number(a.userIdle);
  for (const k of ["idleTraffic", "messages", "interval", "openHours", "pollMs"]) a[k] = Number(a[k]);
  if (a.wait !== undefined) a.wait = Number(a.wait);
  a.skip = new Set((a.skip ?? "").split(",").filter(Boolean));
  for (const k of a.skip) if (!["idle-traffic", "new-mail", "after-hours"].includes(k)) throw new Error(`--skip: unknown part ${k}`);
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

function duBytes(dirs) {
  let total = 0;
  for (const dir of [dirs].flat()) {
    if (!fs.existsSync(dir)) continue;
    // -k: kilobytes allocated on disk; -x: stay on this file system.
    const r = spawnSync("du", ["-skx", dir], { encoding: "utf8" });
    // An app's sandbox container needs Full Disk Access; a partial count would be wrong.
    if (/Operation not permitted|Permission denied/.test(r.stderr)) throw new Error(`du cannot read all of ${dir}; give the terminal Full Disk Access`);
    total += Number(r.stdout.split("\t")[0] || 0) * 1024;
  }
  return total;
}

/**
 * The sockets of the given processes right now, keyed by pid and socket, with their
 * remote end; used to see the first connection to the test server. nettop for a
 * list of pids answers in milliseconds.
 */
function sockets(pids) {
  const out = new Map();
  for (const pid of pids) {
    const r = spawnSync("nettop", ["-m", "tcp", "-L", "1", "-n", "-x", "-p", String(pid)], { encoding: "utf8" });
    for (const line of r.stdout.split("\n")) {
      const f = line.split(",");
      if (f.length >= 6 && /^tcp[46] /.test(f[1])) out.set(`${pid} ${f[1]}`, { socket: f[1] });
    }
  }
  return out;
}

// Runs a command under a pseudo-terminal and copies its output to stdout as it comes:
// nettop holds its output back when it does not write to a terminal.
const PTY_RUN = `import os, pty, sys
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[1], sys.argv[1:])
while True:
    try:
        data = os.read(fd, 65536)
    except OSError:
        break
    if not data:
        break
    sys.stdout.buffer.write(data.replace(b"\\r", b""))
    sys.stdout.buffer.flush()`;

/**
 * The traffic of the app's processes. One `nettop -P` runs for the whole measurement,
 * printing every process's bytes once a second. In that mode the counts grow from the
 * moment nettop started and keep what closed connections moved, which a single
 * `nettop -L 1` sample does not: it counts only the sockets still open. `track()`
 * adds the app's pids as they appear; `start()` takes each pid's count then as its
 * baseline, and a pid first seen later counts from zero.
 */
class Traffic {
  constructor() {
    this.counts = new Map();
    this.pids = new Set();
    this.base = null;
    this.proc = spawn("python3", ["-c", PTY_RUN, "nettop", "-P", "-L", "0", "-s", "1", "-x", "-J", "bytes_in,bytes_out"], {
      stdio: ["ignore", "pipe", "ignore"],
    });
    let rest = "";
    this.proc.stdout.setEncoding("utf8");
    this.proc.stdout.on("data", (chunk) => {
      const lines = (rest + chunk).split("\n");
      rest = lines.pop();
      for (const line of lines) {
        const m = /^(.*)\.(\d+),(\d+),(\d+),/.exec(line);
        if (m) this.counts.set(Number(m[2]), { in: Number(m[3]), out: Number(m[4]) });
      }
    });
  }
  track(pids) {
    for (const pid of pids) this.pids.add(pid);
    return this;
  }
  start() {
    this.base = new Map();
    for (const pid of this.pids) this.base.set(pid, this.counts.get(pid) ?? { in: 0, out: 0 });
  }
  #sum(f) {
    let total = 0;
    for (const pid of this.pids) {
      const c = this.counts.get(pid);
      if (c) total += f(c, this.base?.get(pid) ?? { in: 0, out: 0 });
    }
    return total;
  }
  /** Bytes received by the tracked processes since start(). */
  get received() {
    return this.#sum((c, b) => Math.max(0, c.in - b.in));
  }
  /** Bytes sent by the tracked processes since start(). */
  get sent() {
    return this.#sum((c, b) => Math.max(0, c.out - b.out));
  }
  /** Bytes moved in both directions by the tracked processes; only ever grows. */
  get moved() {
    return this.#sum((c) => c.in + c.out);
  }
  stop() {
    this.proc.kill();
  }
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
/**
 * Whether any of the processes has a TCP connection to the port, and, when `addrs`
 * is given, to one of those addresses. nettop writes the remote end as
 * `1.2.3.4:443` for IPv4 and `2001:db8::1.443` for IPv6.
 */
function hasConnection(sample, port, addrs) {
  for (const { socket } of sample.values()) {
    const m = /^(tcp[46]) [^,]*<->(.*)$/.exec(socket);
    if (!m) continue;
    const sep = m[1] === "tcp4" ? m[2].lastIndexOf(":") : m[2].lastIndexOf(".");
    if (sep < 0 || m[2].slice(sep + 1) !== String(port)) continue;
    const host = m[2].slice(0, sep).replace(/%.*$/, "").toLowerCase();
    if (!addrs || addrs.has(host) || addrs.has(host.replace(/^::ffff:/, ""))) return true;
  }
  return false;
}

/** The addresses of the server named (as a URL or a host) by an environment variable. */
async function serverAddrs(name) {
  const value = process.env[name];
  if (!value) throw new Error(`--server-env: ${name} is not set`);
  const host = /^[a-z]+:\/\//i.test(value) ? new URL(value).hostname : value.replace(/[:/].*$/, "");
  const found = await dns.lookup(host, { all: true });
  if (!found.length) throw new Error(`--server-env: ${name} did not resolve`);
  return new Set(found.map((x) => x.address.toLowerCase()));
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
const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : Math.round(((s[m - 1] + s[m]) / 2) * 100) / 100;
};
const mib = (b) => Math.round((b / 1048576) * 10) / 10;

// ---- measurement -------------------------------------------------------------

async function measure(a) {
  const traffic = new Traffic();
  try {
    await measureRun(a, traffic);
  } finally {
    traffic.stop();
  }
}

async function measureRun(a, traffic) {
  if (!a.app || !a.round || !a.bundle || !a.offline || (!a.data && !a.newFolderIn && !a.noData)) {
    throw new Error("measure needs --app, --round, --bundle, --offline and --data, --new-folder-in or --no-data");
  }
  const addrs = a.serverEnv ? await serverAddrs(a.serverEnv) : null;
  if (addrs) log(`test server resolved (${addrs.size} addresses, not shown)`);
  const bundle = path.resolve(a.bundle);
  const version = plist(bundle, "CFBundleShortVersionString");
  const build = spawnSync("plutil", ["-extract", "CFBundleVersion", "raw", "-o", "-", path.join(bundle, "Contents/Info.plist")], { encoding: "utf8" }).stdout.trim();
  const appBytes = duBytes(bundle);
  log(`${a.app} ${version} (${build}); app ${mib(appBytes)} MiB; load ${load()}`);
  const loads = [load()];

  // Wait for the app.
  let pid = null;
  if (a.process) {
    // Checked often: an app whose account is already added connects within a second of starting.
    while (!(pid = mainPid(bundle))) await sleep(200);
    log(`app running (pid ${pid})${a.idleOnly ? "" : "; waiting for the account"}`);
  }

  // Start signal.
  let dataDir = a.data ? a.data.map((d) => path.resolve(d)) : null;
  let t0;
  let preAccount = null;
  if (a.idleOnly) {
    // The app's first sync was measured by an earlier run; only memory and idle
    // processor use are taken now, on the app as it runs.
    t0 = Date.now();
    log("idle only: no start signal, no sync");
  } else if (a.newFolderIn) {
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
    const moved = () => traffic.track(tree(pid, bundle).map((p) => p.pid)).moved;
    let prev = moved();
    let still = Date.now();
    while (Date.now() - still < 30000) {
      await sleep(2000);
      const n = moved();
      if (n - prev > 16 * 1024) still = Date.now();
      prev = n;
    }
    log("network still for 30 s; waiting for the account");
    for (;;) {
      await sleep(2000);
      const n = moved();
      if (n - prev > 256 * 1024) break;
      prev = n;
    }
    t0 = Date.now();
    log("network traffic started; sync started");
  } else if (a.start === "quiet") {
    const launched = Date.now();
    let seen = null;
    let lastSeen = Date.now();
    while (Date.now() - lastSeen < 60000) {
      const pids = tree(pid, bundle).map((p) => p.pid);
      if (hasConnection(sockets(pids), a.port, addrs)) {
        lastSeen = Date.now();
        if (seen === null) {
          seen = Math.round((lastSeen - launched) / 1000);
          log(`a connection to ${addrs ? "the test server" : `port ${a.port}`} before any account, ${seen} s after the wait began`);
        }
      }
      await sleep(250);
    }
    preAccount = seen === null ? { connectionSeen: false } : { connectionSeen: true, firstSecondsAfterWait: seen, lastSecondsAfterWait: Math.round((lastSeen - launched) / 1000) };
    log("no connection to the test server for 60 s; ready for the account");
    for (;;) {
      const pids = tree(pid, bundle).map((p) => p.pid);
      traffic.track(pids);
      if (hasConnection(sockets(pids), a.port, addrs)) break;
      await sleep(250);
    }
    t0 = Date.now();
    log("new connection to the test server; sync started");
  } else if (a.start === "data") {
    const s0 = duBytes(dataDir);
    while (Math.abs(duBytes(dataDir) - s0) < 64 * 1024) await sleep(1000);
    t0 = Date.now();
    log("data changed; sync started");
  } else {
    for (;;) {
      // The counts when the connection is seen are the baseline.
      const pids = tree(pid, bundle).map((p) => p.pid);
      traffic.track(pids);
      if (hasConnection(sockets(pids), a.port, addrs)) break;
      await sleep(250);
    }
    t0 = Date.now();
    log(`first connection to ${addrs ? "the test server on " : ""}port ${a.port}; sync started`);
  }
  if (a.process && !["connection", "quiet"].includes(a.start)) traffic.track(tree(pid, bundle).map((p) => p.pid));
  traffic.start();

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
  let lastNet = a.process ? traffic.moved : 0;
  let lastLog = 0;
  let unfinished = null;
  let receivedAtChange = 0;
  while (!a.idleOnly) {
    await sleep(1000);
    const size = dataDir ? duBytes(dataDir) : 0;
    let net = 0;
    if (a.process) {
      net = traffic.track(tree(pid, bundle).map((p) => p.pid)).moved;
    }
    // Keep-alives (IDLE, NOOP) move a few hundred bytes; 16 KB a sample is activity.
    if (Math.abs(size - lastSize) > 0 || net - lastNet > 16 * 1024) {
      lastChange = Date.now();
      receivedAtChange = traffic.received;
    }
    lastSize = size;
    lastNet = net;
    if (Date.now() - lastLog > 30000) {
      log(`data ${mib(size)} MiB, received ${mib(traffic.received)} MiB, still for ${Math.round((Date.now() - lastChange) / 1000)} s`);
      lastLog = Date.now();
    }
    if (Date.now() - lastChange >= a.quiet * 1000) break;
    if (a.maxSync && Date.now() - t0 >= a.maxSync * 1000) {
      unfinished = { afterSeconds: Math.round((Date.now() - t0) / 1000), networkMiB: mib(net) };
      break;
    }
  }
  const syncSeconds = unfinished || a.idleOnly ? null : Math.round((lastChange - t0) / 100) / 10;
  // The bytes received up to the last change, so that the still period adds nothing.
  const receivedBytes = a.process ? (unfinished ? traffic.received : receivedAtChange) : null;
  const syncDiskBytes = dataDir ? duBytes(dataDir) : null;
  if (!a.idleOnly) log(unfinished ? `first sync not finished after ${unfinished.afterSeconds} s (${unfinished.networkMiB} MiB moved)` : `first sync ${syncSeconds} s`);
  if (receivedBytes !== null && !a.idleOnly) log(`received during the first sync: ${mib(receivedBytes)} MiB`);
  loads.push(load());

  // Memory, then idle processor use.
  let memory = null;
  let idle = null;
  let idleAfterSync = null;
  let settledAfter = null;
  let backgroundUnfinished = false;
  if (a.process && !a.syncOnly) {
    // Watches the data and the network every 2 s while it waits, for --settle.
    // Returns false as soon as the machine stops being calm when `strict`.
    const calm = () => !a.userIdle || (frontPid() === pid && userIdleSeconds() >= a.userIdle);
    let calmThroughout = true;
    const watch = async (ms, strict = false) => {
      const until = Date.now() + ms;
      while (Date.now() < until) {
        await sleep(Math.min(2000, until - Date.now()));
        const size = dataDir ? duBytes(dataDir) : 0;
        const net = traffic.track(tree(pid, bundle).map((p) => p.pid)).moved;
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
    const windows = [];
    while (windows.length < a.idleWindows) {
      await waitCalm();
      const w = await window(Boolean(a.userIdle));
      if (w) windows.push(w);
      loads.push(load());
    }
    const med = (k) => median(windows.map((w) => w[k]));
    idle = { percentOfOneCore: med("percentOfOneCore"), activityMonitorPercent: med("activityMonitorPercent"), windowSeconds: a.idle, windows };
    if (a.userIdle) idle.droppedWindows = dropped;
  }

  const diskBytes = a.syncOnly ? null : dataDir ? duBytes(dataDir) : null;
  if (!a.syncOnly) log(`data on disk ${diskBytes === null ? "not measured" : `${mib(diskBytes)} MiB`}`);
  const run = {
    measured: new Date().toISOString().slice(0, 10),
    firstSyncSeconds: syncSeconds,
    ...(unfinished ? { firstSyncUnfinished: unfinished } : {}),
    receivedMiB: receivedBytes === null ? null : mib(receivedBytes),
    diskMiBAtSyncEnd: syncDiskBytes === null ? null : mib(syncDiskBytes),
    ...(a.startedAt ? { startSetByHand: true } : {}),
    ...(preAccount ? { beforeAccount: preAccount } : {}),
    load: loads,
  };
  const full = !a.syncOnly && a.process;
  const entry = {
    app: a.app,
    round: a.round,
    ...(a.variant ? { variant: a.variant } : {}),
    version,
    build,
    offline: a.offline,
    ...(a.offlineShort ? { offlineShort: a.offlineShort } : {}),
    machine: machine(),
    metrics: {
      ...(full ? { memory, idleCpu: idle, ...(idleAfterSync ? { idleCpuAfterSync: idleAfterSync } : {}) } : {}),
      ...(a.syncOnly ? {} : { diskMiB: diskBytes === null ? null : mib(diskBytes) }),
      appMiB: mib(appBytes),
    },
    method: {
      start: a.newFolderIn
        ? "new data folder"
        : a.start === "data"
          ? "first change of the data"
          : a.start === "network"
            ? "first network traffic of over 256 KB in 2 s after 30 s still"
            : a.start === "quiet"
              ? `first new connection to ${a.serverEnv ? "the test server on " : ""}port ${a.port} after 60 s without one`
              : `first connection to ${a.serverEnv ? "the test server on " : ""}port ${a.port}`,
      quietSeconds: a.quiet,
      ...(a.settle ? { idleAfterStillSeconds: a.settle, idleStartedAfterSeconds: settledAfter, ...(backgroundUnfinished ? { backgroundUnfinished: true } : {}) } : {}),
      ...(a.userIdle ? { calm: `app in front and no keyboard or mouse input for ${a.userIdle} s, for the memory samples and every idle window` } : {}),
      endSignal: !dataDir ? "network still" : a.process ? "data and network still" : "data still",
      received: a.process ? "bytes received by the app's processes (nettop, running throughout, summed over the processes) from the start to the last change" : "not measured",
      memory: a.process ? "physical footprint of the app's own processes (its bundle and WebKit services); activityMonitor: every process macOS holds it responsible for" : "not measured",
    },
    ...(a.note ? { note: a.note } : {}),
  };
  if (a.dryRun) {
    console.log(JSON.stringify({ entry, run }, null, 2));
    return;
  }
  record(entry, a.idleOnly ? null : run, a.run);
}

// ---- steady use (D110) -------------------------------------------------------

/** Median, minimum and maximum of a list of numbers. */
const spread = (xs) => (xs.length ? { median: median(xs), min: Math.min(...xs), max: Math.max(...xs) } : null);

/**
 * Changes of the app's data folders, found by looking at the files' modification times
 * and sizes (`lstat`, nothing is opened) every `pollMs` milliseconds. Each change is
 * kept as the modification time the file now has, which the kernel set when the app
 * wrote, so a change is dated to the write and not to the poll that noticed it (a
 * poll that misses a write only brings the next one's time later). File system events
 * (`fs.watch`) were tried first and delivered none for an app's writes to its SQLite
 * file on the measuring Mac. A walk of the folders is also timed: the middle of the
 * walks is the resolution of the result.
 */
class DataWatch {
  constructor(dirs, pollMs = 200) {
    this.dirs = dirs;
    this.pollMs = pollMs;
    this.times = [];
    this.walks = [];
    this.seen = new Map();
    this.running = true;
    for (const d of dirs) if (!fs.existsSync(d)) throw new Error(`--data ${d} does not exist`);
    this.scan(true);
    this.loop = this.run();
  }
  /** One walk over the folders; the first one only records what is there. */
  scan(first = false) {
    const t0 = performance.now();
    const stack = [...this.dirs];
    const now = new Map();
    while (stack.length) {
      const dir = stack.pop();
      let entries;
      try {
        entries = fs.readdirSync(dir, { withFileTypes: true });
      } catch {
        continue;
      }
      for (const e of entries) {
        const full = path.join(dir, e.name);
        if (e.isDirectory()) {
          stack.push(full);
          continue;
        }
        try {
          const st = fs.lstatSync(full);
          now.set(full, `${st.mtimeMs}:${st.size}`);
          if (!first && this.seen.get(full) !== `${st.mtimeMs}:${st.size}`) this.times.push(st.mtimeMs);
        } catch {
          // the file went away between the listing and the stat
        }
      }
    }
    this.seen = now;
    if (!first) this.walks.push(performance.now() - t0);
  }
  async run() {
    while (this.running) {
      await sleep(this.pollMs);
      this.scan();
    }
  }
  /** The time of the first change at or after `t`, or null. */
  firstAtOrAfter(t) {
    return this.times.filter((x) => x >= t).reduce((m, x) => (m === null || x < m ? x : m), null);
  }
  /** The time of the last change before `t`, or null. */
  lastBefore(t) {
    return this.times.filter((x) => x < t).reduce((m, x) => (m === null || x > m ? x : m), null);
  }
  count(from, to) {
    return this.times.filter((x) => x >= from && x < to).length;
  }
  /** Median walk time in ms and the number of files seen, for the method note. */
  stats() {
    return { files: this.seen.size, medianWalkMs: this.walks.length ? Math.round(median(this.walks) * 10) / 10 : null, pollMs: this.pollMs };
  }
  async stop() {
    this.running = false;
    await this.loop;
  }
}

async function steady(a) {
  if (!a.app || !a.round || !a.bundle || !a.data || !a.learns) throw new Error("steady needs --app, --round, --bundle, --data and --learns");
  const bundle = path.resolve(a.bundle);
  const version = plist(bundle, "CFBundleShortVersionString");
  const build = spawnSync("plutil", ["-extract", "CFBundleVersion", "raw", "-o", "-", path.join(bundle, "Contents/Info.plist")], { encoding: "utf8" }).stdout.trim();
  if (!a.dryRun) {
    const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
    const e = data.entries.find((x) => key(x) === key(a));
    if (!e) throw new Error(`no entry for ${label(a)} in the ${a.round} round: measure its first sync first`);
    if (e.version !== version || e.build !== build) throw new Error(`the entry is of ${e.version} (${e.build}), the app is ${version} (${build}): measure its first sync again first`);
  }
  const want = (part) => !a.skip.has(part);
  const dataDirs = a.data.map((d) => path.resolve(d));
  const pid = mainPid(bundle);
  if (!pid) throw new Error("the app is not running");
  const alive = () => {
    if (mainPid(bundle) !== pid) throw new Error(`the app's main process is no longer pid ${pid}: it quit or restarted, the run is void`);
  };
  const sleeper = spawn("caffeinate", ["-i", "-w", String(process.pid)], { stdio: "ignore" });
  const traffic = new Traffic();
  const watch = new DataWatch(dataDirs, a.pollMs);
  let mailer = null;
  const loads = [load()];
  const stalls = { count: 0, longestSeconds: 0 };
  const started = Date.now();
  const syncedAt = a.syncedAt ? Date.parse(a.syncedAt) : started;
  if (Number.isNaN(syncedAt)) throw new Error("--synced-at needs an ISO time");
  log(`${a.app} ${version} (${build}), pid ${pid}; learns of new mail: ${a.learns}`);

  /** Waits until `until` (ms), keeping the traffic's pids current; notes when the Mac or the script stalled. */
  const wait = async (until) => {
    let last = Date.now();
    while (Date.now() < until) {
      await sleep(Math.min(2000, Math.max(0, until - Date.now())));
      const now = Date.now();
      if (now - last > 30000) {
        stalls.count++;
        stalls.longestSeconds = Math.max(stalls.longestSeconds, Math.round((now - last) / 1000));
        log(`a stall of ${Math.round((now - last) / 1000)} s (the Mac slept or was busy)`);
      }
      last = now;
      traffic.track(tree(pid, bundle).map((p) => p.pid));
    }
  };
  const run = { measured: new Date().toISOString().slice(0, 10), startedAt: new Date(started).toISOString() };
  try {
    traffic.track(tree(pid, bundle).map((p) => p.pid));
    // a. settle
    const settle = a.settle ?? 360;
    if (settle) {
      log(`settling: waiting for the data and the network to be still for ${settle} s`);
      let lastNet = traffic.moved;
      let lastChange = Date.now();
      while (Date.now() - lastChange < settle * 1000) {
        await wait(Date.now() + 2000);
        const net = traffic.moved;
        if (net - lastNet > 16 * 1024 || watch.count(Date.now() - 2500, Date.now()) > 0) lastChange = Date.now();
        lastNet = net;
        if (Date.now() - started > 3600000) throw new Error("the app did not settle within an hour");
      }
      run.settledAfterSeconds = Math.round((Date.now() - started) / 1000);
      log(`settled ${run.settledAfterSeconds} s after the run began`);
    }

    // b. idle traffic
    if (want("idle-traffic") && a.idleTraffic > 0) {
      alive();
      log(`idle traffic: ${a.idleTraffic} s with no new mail`);
      traffic.start();
      const t0 = Date.now();
      const series = [];
      let prev = { in: 0, out: 0 };
      for (let w = 0; w * 600 < a.idleTraffic; w++) {
        await wait(t0 + Math.min((w + 1) * 600, a.idleTraffic) * 1000);
        const cur = { in: traffic.received, out: traffic.sent };
        series.push({ minute: Math.round(((w + 1) * 600 > a.idleTraffic ? a.idleTraffic : (w + 1) * 600) / 60), receivedKiB: Math.round((cur.in - prev.in) / 1024), sentKiB: Math.round((cur.out - prev.out) / 1024) });
        prev = cur;
        log(`idle traffic after ${series.at(-1).minute} min: received ${Math.round(cur.in / 1024)} KiB, sent ${Math.round(cur.out / 1024)} KiB`);
      }
      run.idleTraffic = {
        seconds: Math.round((Date.now() - t0) / 1000),
        receivedMiB: Math.round((traffic.received / 1048576) * 1000) / 1000,
        sentMiB: Math.round((traffic.sent / 1048576) * 1000) / 1000,
        dataChanges: watch.count(t0, Date.now()),
        tenMinuteKiB: series,
      };
      loads.push(load());
    }

    // c. new mail
    if (want("new-mail") && a.messages > 0) {
      alive();
      const measured = await Jmap.connect("NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD");
      const sender = await Jmap.connect("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2");
      mailer = { measured, sender };
      const to = (await measured.identity()).email;
      const from = await sender.identity();
      const runId = `${started.toString(36)}`;
      const maxWait = (a.wait ?? Math.max(30, a.interval - 15)) * 1000;
      const first = Date.now() + 5000;
      const messages = [];
      const net0 = { in: traffic.received, out: traffic.sent };
      for (let n = 1; n <= a.messages; n++) {
        await wait(first + (n - 1) * a.interval * 1000);
        alive();
        const quietSince = watch.lastBefore(Date.now());
        const sent = await sendProbe(sender, from, to, runId, n);
        // The first change at or after the answer to the submission; a change that began
        // while the request was under way is kept apart, since it may be the message already.
        let change = null;
        while (Date.now() - sent.ended < maxWait) {
          change = watch.firstAtOrAfter(sent.ended);
          if (change) break;
          await sleep(50);
        }
        const early = watch.firstAtOrAfter(sent.began);
        const m = {
          n,
          latencyMs: change ? Math.round(change - sent.ended) : null,
          submissionMs: sent.ended - sent.began,
          quietBeforeSeconds: quietSince ? Math.round((sent.began - quietSince) / 1000) : null,
          ...(early && early < sent.ended ? { changeBeforeAnswer: true } : {}),
        };
        messages.push(m);
        log(`message ${n}: ${m.latencyMs === null ? `no change within ${Math.round(maxWait / 1000)} s (missed)` : `first change ${m.latencyMs} ms after the submission`}${m.changeBeforeAnswer ? " (a change was seen before the answer)" : ""}`);
      }
      run.newMail = {
        messages,
        intervalSeconds: a.interval,
        waitSeconds: Math.round(maxWait / 1000),
        networkKiB: { received: Math.round((traffic.received - net0.in) / 1024), sent: Math.round((traffic.sent - net0.out) / 1024) },
      };
      loads.push(load());
    }

    // d. after hours
    if (want("after-hours")) {
      const target = syncedAt + a.openHours * 3600000;
      if (Date.now() < target) log(`waiting until the app has been open ${a.openHours} h since its first sync (${Math.round((target - Date.now()) / 60000)} min)`);
      await wait(target);
      alive();
      const own = [];
      const grouped = [];
      let ps = [];
      for (let i = 0; i < a.samples; i++) {
        if (i) await wait(Date.now() + a.sampleGap * 1000);
        ps = tree(pid, bundle);
        own.push(sum(ps.filter((p) => p.own), "footprint"));
        grouped.push(sum(ps, "footprint"));
        log(`memory sample ${i + 1}: ${mib(own.at(-1))} MiB in ${ps.filter((p) => p.own).length} own processes, ${mib(grouped.at(-1))} MiB grouped`);
      }
      const windows = [];
      for (let i = 0; i < a.idleWindows; i++) {
        const cpu0 = new Map(tree(pid, bundle).map((p) => [p.pid, p.cpuNs]));
        const w0 = Date.now();
        await wait(w0 + a.idle * 1000);
        alive();
        const end = tree(pid, bundle);
        const wall = (Date.now() - w0) * 1e6;
        const used = (list) => list.reduce((s, p) => s + p.cpuNs - (cpu0.get(p.pid) ?? 0), 0);
        const pct = (ns) => Math.round((ns / wall) * 10000) / 100;
        windows.push({ percentOfOneCore: pct(used(end.filter((p) => p.own))), activityMonitorPercent: pct(used(end)), seconds: Math.round(wall / 1e9) });
        log(`processor use ${windows.at(-1).percentOfOneCore} % of one core over ${windows.at(-1).seconds} s`);
      }
      run.afterHours = {
        openHours: Math.round(((Date.now() - syncedAt) / 3600000) * 100) / 100,
        memory: { medianMiB: mib(median(own)), samplesMiB: own.map(mib), activityMonitorMiB: mib(median(grouped)), processes: ps.filter((p) => p.own).map((p) => p.name) },
        idleCpu: {
          percentOfOneCore: median(windows.map((w) => w.percentOfOneCore)),
          activityMonitorPercent: median(windows.map((w) => w.activityMonitorPercent)),
          windowSeconds: a.idle,
          windows,
        },
      };
      loads.push(load());
    }
    run.dataChangesInRun = watch.times.length;
    run.dataWatch = watch.stats();
    run.stalls = stalls;
    run.load = loads;
  } finally {
    await watch.stop();
    traffic.stop();
    sleeper.kill();
    if (mailer) {
      try {
        const n = (await cleanProbes(mailer.sender)) + (await cleanProbes(mailer.measured));
        log(`deleted ${n} probe messages`);
      } catch (e) {
        console.error(`the probe messages were not all deleted (${e.message}); run: node scripts/compare-steady-mail.mjs clean`);
      }
    }
  }
  const info = {
    learns: a.learns,
    method: {
      newMail: `${a.messages} synthetic messages from a second test account, one every ${a.interval} s; from the end of the submission to the first change of a file in the app's data folder after it (modification times, looked at every ${a.pollMs} ms), which is when the app has stored the message and not when it shows it`,
      idleTraffic: `bytes sent and received by the app's processes over ${a.idleTraffic} s, no new mail (nettop -P, as for the first sync)`,
      afterHours: `memory and idle processor use as for the first sync's row (${a.samples} samples ${a.sampleGap} s apart; ${a.idleWindows} windows of ${a.idle} s), once the app had been open ${a.openHours} h since its first sync`,
    },
  };
  if (a.dryRun) {
    console.log(JSON.stringify({ entry: { app: a.app, round: a.round, version, build }, steady: info, run }, null, 2));
    return;
  }
  recordSteady(a, info, run, a.run);
}

/** The summary of an entry's steady-use runs: each measurement's median, minimum and maximum over the runs. */
function summarizeSteady(runs) {
  const ok = runs.filter((r) => !r.excluded);
  const nm = ok.filter((r) => r.newMail);
  const perRun = nm.map((r) => r.newMail.messages.filter((m) => m.latencyMs !== null).map((m) => m.latencyMs / 1000));
  const all = perRun.flat();
  const it = ok.filter((r) => r.idleTraffic);
  const ah = ok.filter((r) => r.afterHours);
  return {
    runs: ok.length,
    newMail: nm.length
      ? {
          runs: nm.length,
          messages: nm.reduce((s, r) => s + r.newMail.messages.length, 0),
          missed: nm.reduce((s, r) => s + r.newMail.messages.filter((m) => m.latencyMs === null).length, 0),
          ...(all.length ? { medianSeconds: median(perRun.filter((x) => x.length).map(median)), minSeconds: Math.min(...all), maxSeconds: Math.max(...all), runMediansSeconds: perRun.filter((x) => x.length).map(median) } : {}),
        }
      : null,
    idleTraffic: it.length
      ? { runs: it.length, seconds: it[0].idleTraffic.seconds, receivedMiB: spread(it.map((r) => r.idleTraffic.receivedMiB)), sentMiB: spread(it.map((r) => r.idleTraffic.sentMiB)), dataChanges: spread(it.map((r) => r.idleTraffic.dataChanges)) }
      : null,
    afterHours: ah.length
      ? { runs: ah.length, openHours: median(ah.map((r) => r.afterHours.openHours)), memoryMiB: spread(ah.map((r) => r.afterHours.memory.medianMiB)), idleCpuPercent: spread(ah.map((r) => r.afterHours.idleCpu.percentOfOneCore)), activityMonitorMiB: spread(ah.map((r) => r.afterHours.memory.activityMonitorMiB)) }
      : null,
  };
}

/** Adds a steady-use run to the entry of its row, or replaces run `replace` (1-based). */
function recordSteady(a, info, run, replace) {
  const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
  const e = data.entries.find((x) => key(x) === key(a));
  const old = e.steady ?? { runs: [] };
  const runs = old.runs;
  if (replace) {
    if (replace < 1 || replace > runs.length + 1) throw new Error(`--run ${replace}: the entry has ${runs.length} steady-use runs`);
    runs[replace - 1] = { run: replace, ...run };
  } else {
    runs.push({ run: runs.length + 1, ...run });
  }
  e.steady = { ...info, ...(a.note ? { note: a.note } : old.note ? { note: old.note } : {}), summary: summarizeSteady(runs), runs };
  fs.writeFileSync(resultsFile, `${JSON.stringify(data, null, 2)}\n`);
  log(`recorded steady-use run ${replace ?? runs.length} of ${label(e)} in ${path.relative(root, resultsFile)} (${runs.length} runs)`);
}

const key = (e) => `${e.app}\u0000${e.round ?? ""}\u0000${e.variant ?? ""}`;

/** The first sync of an entry from its runs: median, minimum and maximum (D108). */
function summarize(all) {
  const runs = all.filter((r) => !r.syncExcluded);
  const done = runs.filter((r) => r.firstSyncSeconds !== null);
  const secs = done.map((r) => r.firstSyncSeconds);
  const recv = done.map((r) => r.receivedMiB).filter((x) => x !== null);
  return {
    firstSyncSeconds: secs.length ? median(secs) : null,
    firstSync: {
      runs: runs.length,
      finishedRuns: done.length,
      ...(all.length > runs.length ? { excludedRuns: all.length - runs.length } : {}),
      ...(secs.length ? { medianSeconds: median(secs), minSeconds: Math.min(...secs), maxSeconds: Math.max(...secs) } : {}),
    },
    ...(recv.length ? { receivedMiB: { median: median(recv), min: Math.min(...recv), max: Math.max(...recv) } } : {}),
  };
}

/**
 * Adds a run to the entry of its row (app, round, variant), or replaces run `replace`
 * (1-based). A run of another version starts the entry again. Memory, idle processor
 * use and disk of a sync-only run keep the values of the entry's last full run.
 */
function record(entry, run, replace) {
  const data = fs.existsSync(resultsFile)
    ? JSON.parse(fs.readFileSync(resultsFile, "utf8"))
    : { about: "Comparison with other mail apps (D107, D108). Written by scripts/compare-apps.mjs and scripts/compare-mailbox.mjs; do not edit by hand.", mailbox: null, entries: [] };
  const old = data.entries.find((e) => key(e) === key(entry));
  let runs = [];
  let kept = {};
  if (old && old.version === entry.version && old.build === entry.build) {
    runs = old.runs ?? [];
    for (const k of ["memory", "idleCpu", "idleCpuAfterSync", "diskMiB"]) if (old.metrics?.[k] !== undefined) kept[k] = old.metrics[k];
    if (old.steady) entry.steady = old.steady;
    // A note added with annotate describes the entry, not one run, so a later run without --note keeps it.
    if (entry.note === undefined && old.note !== undefined) entry.note = old.note;
  }
  if (old?.unpublished) entry.unpublished = true;
  if (old && !(old.version === entry.version && old.build === entry.build)) {
    log(`the recorded ${entry.app} entry is of another version; starting it again`);
  }
  if (!run) {
    // --idle-only: the entry's memory and idle processor use change; its runs do not.
  } else if (replace) {
    if (replace < 1 || replace > runs.length + 1) throw new Error(`--run ${replace}: the entry has ${runs.length} runs`);
    runs[replace - 1] = { run: replace, ...run };
  } else {
    runs.push({ run: runs.length + 1, ...run });
  }
  const metrics = { ...kept, ...entry.metrics };
  const out = {
    ...entry,
    measured: [...new Set(runs.map((r) => r.measured))].join(", "),
    metrics: { ...summarize(runs), memory: metrics.memory ?? null, idleCpu: metrics.idleCpu ?? null, ...(metrics.idleCpuAfterSync ? { idleCpuAfterSync: metrics.idleCpuAfterSync } : {}), diskMiB: metrics.diskMiB ?? null, appMiB: metrics.appMiB },
    runs,
  };
  data.entries = data.entries.filter((e) => key(e) !== key(entry));
  data.entries.push(out);
  fs.writeFileSync(resultsFile, `${JSON.stringify(data, null, 2)}\n`);
  log(run ? `recorded run ${replace ?? runs.length} of ${label(out)} in ${path.relative(root, resultsFile)} (${runs.length} runs)` : `recorded memory and idle processor use of ${label(out)} in ${path.relative(root, resultsFile)} (${runs.length} runs)`);
}

/** The row's name: the app and, for a second row of the same app, its variant. */
const label = (e) => `${e.app}${e.variant ? ` (${e.variant})` : ""}`;


/** The Activity Monitor grouping of an entry, for the notes under the table. */
function groupedNote(e) {
  const g = e.metrics.memory?.activityMonitor;
  if (!g) return "";
  const cpu = e.metrics.idleCpu?.activityMonitorPercent;
  return `With every process macOS holds it responsible for, as Activity Monitor groups them: ${g.medianMiB.toLocaleString("en-US")} MiB${cpu === undefined ? "" : ` and ${cpu} % idle`}.`;
}

/** Row order: the apps in this order, and for each app its default row before its variants. */
const APP_ORDER = ["NoMailer", "Allodia Mail & Calendar", "Thunderbird", "Outlook for Mac", "Apple Mail"];
const ROUNDS = ["JMAP", "IMAP"];
const rank = (e) => {
  const i = APP_ORDER.indexOf(e.app);
  return (i < 0 ? APP_ORDER.length : i) * 2 + (e.variant ? 1 : 0);
};

/** "95 s (90 to 102)", with the number of runs when it is not yet three (D108). */
function firstSyncCell(m) {
  const f = m.firstSync;
  const unfinished = (f?.runs ?? 1) > (f?.finishedRuns ?? 1);
  if (!f || f.medianSeconds === undefined) return unfinished ? "not finished" : "not measured";
  const range = f.runs > 1 ? ` (${f.minSeconds.toLocaleString("en-US")} to ${f.maxSeconds.toLocaleString("en-US")})` : "";
  const runs = f.runs < 3 ? `, ${f.runs} of 3 runs` : "";
  const notDone = unfinished ? `, ${f.runs - f.finishedRuns} not finished` : "";
  return `${f.medianSeconds.toLocaleString("en-US")} s${range}${runs}${notDone}`;
}

/** "2.1 s (0.4 to 5.3)": seconds, with the range when it is not one value. */
const secs = (x) => `${x.toLocaleString("en-US", { maximumFractionDigits: 1 })} s`;
const mibs = (x) => `${x.toLocaleString("en-US", { maximumFractionDigits: 2 })} MiB`;
const rangeOf = (sp, f) => (sp.min === sp.max ? "" : ` (${f(sp.min)} to ${f(sp.max)})`);
const ofThree = (n) => (n < 3 ? `, ${n} of 3 runs` : "");

/** The cells of one app's steady-use row (D110), or null when none was measured. */
function steadyRow(e) {
  const st = e.steady ? summarizeSteady(e.steady.runs) : null;
  if (!st) return null;
  const nm = st.newMail;
  const newMail = !nm ? "not measured" : nm.medianSeconds === undefined ? `no message seen in ${nm.messages}` : `${secs(nm.medianSeconds)} (${secs(nm.minSeconds)} to ${secs(nm.maxSeconds)})${nm.missed ? `, ${nm.missed} of ${nm.messages} not seen` : ""}${ofThree(nm.runs)}`;
  const it = st.idleTraffic;
  const traffic = !it ? "not measured" : `${mibs(it.receivedMiB.median)} received, ${mibs(it.sentMiB.median)} sent${ofThree(it.runs)}`;
  const ah = st.afterHours;
  const mem = !ah ? "not measured" : `${ah.memoryMiB.median.toLocaleString("en-US")} MiB${rangeOf(ah.memoryMiB, (x) => x.toLocaleString("en-US"))}${ofThree(ah.runs)}`;
  const cpu = !ah ? "not measured" : `${ah.idleCpuPercent.median} %${rangeOf(ah.idleCpuPercent, (x) => x)}`;
  return `| ${e.app} ${e.version}${e.variant ? ` (${e.variant})` : ""} | ${e.steady.learns} | ${newMail} | ${traffic} | ${mem} | ${cpu} |`;
}

/** What the steady-use cells leave out, for the notes under the tables. */
function steadyNote(e) {
  const st = e.steady ? summarizeSteady(e.steady.runs) : null;
  if (!st) return "";
  const parts = [];
  if (st.idleTraffic?.dataChanges) parts.push(`its data folder changed ${st.idleTraffic.dataChanges.median.toLocaleString("en-US")} times (median) during the idle hour, so a stored message is seen as the first change after it, which a background write can precede`);
  if (e.steady.note) parts.push(e.steady.note);
  return parts.length ? `Steady use: ${parts.join("; ")}.` : "";
}

const STEADY_HEAD = [
  "| App | How it learns of new mail (from its settings) | New mail stored after (median of the runs' medians of 10 messages, min to max) | Network while idle, one hour (median) | Memory after 4 hours open (median, min to max) | Idle processor use after 4 hours (median, min to max, one core) |",
  "|---|---|---|---|---|---|",
];

/** The tables between the compare: markers of docs/08-performance.md, one per round. */
function updateDoc() {
  const docFile = path.join(root, "docs/08-performance.md");
  const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
  const entries = data.entries.filter((e) => !e.unpublished).sort((x, y) => rank(x) - rank(y));
  const num = (n, unit) => (n === null || n === undefined ? "not measured" : `${n.toLocaleString("en-US")} ${unit}`);
  const row = (e) => {
    const m = e.metrics;
    return `| ${e.app} ${e.version}${e.variant ? ` (${e.variant})` : ""} | ${e.offlineShort ?? e.offline} | ${firstSyncCell(m)} | ${num(m.receivedMiB?.median, "MiB")} | ${num(m.memory?.medianMiB, "MiB")} | ${m.idleCpu?.percentOfOneCore != null ? `${m.idleCpu.percentOfOneCore} %` : "not measured"} | ${num(m.diskMiB, "MiB")} | ${num(m.appMiB, "MiB")} |`;
  };
  const mb = data.mailbox;
  const head = [
    mb
      ? `Mailbox: a test mailbox holding ${(mb.serverMessages ?? mb.messages).toLocaleString("en-US")} messages in all${mb.serverMiB ? ` (${mb.serverMiB.toLocaleString("en-US")} MiB)` : ""}: ${mb.messages.toLocaleString("en-US")} synthetic ones added for the comparison in the Inbox and ${mb.folders.length - 1} other folders (${mb.withAttachment} with an attachment, ${mb.sizeMiB.toLocaleString("en-US")} MiB) and ${mb.heldBeforeSeeding !== undefined ? `${mb.heldBeforeSeeding.toLocaleString("en-US")} messages` : "the rest"} held before the seeding, which other tests of the project use and which are synced too.`
      : "",
    entries[0]
      ? `Measured ${[...new Set(entries.flatMap((e) => e.measured.split(", ")))].sort().join(", ")} on ${entries[0].machine.cpu}, ${entries[0].machine.ramGB} GB of memory, ${entries[0].machine.os}.`
      : "",
  ].filter(Boolean);
  const tables = ROUNDS.filter((r) => entries.some((e) => e.round === r)).flatMap((r) => [
    "",
    `${r} round:`,
    "",
    "| App | Kept offline by default | First sync (median of 3 runs, min to max) | Received during first sync (median) | Memory after sync (median of 3) | Idle processor use (median of three 10-min windows, one core) | Data on disk | App size |",
    "|---|---|---|---|---|---|---|---|",
    ...entries.filter((e) => e.round === r).map(row),
    ...(entries.some((e) => e.round === r && e.steady?.runs?.length)
      ? [
          "",
          `${r} round, steady use (D110): the time is until the app has stored the message, not until it shows it.`,
          "",
          ...STEADY_HEAD,
          ...entries.filter((e) => e.round === r).map(steadyRow).filter(Boolean),
        ]
      : []),
  ]);
  const notes = entries
    .map((e) => [`${label(e)}, ${e.round} round`, e.offlineShort ? `Keeps offline: ${e.offline}.` : "", groupedNote(e), e.note, steadyNote(e)].filter(Boolean))
    .filter((n) => n.length > 1)
    .map(([name, ...text]) => `- ${name}: ${text.join(" ")}`);
  const block = entries.length === 0 ? "No results are recorded yet." : [...head, ...tables, ...(notes.length ? ["", ...notes] : [])].join("\n");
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
  steady: () => steady(a),
  annotate: async () => {
    const data = JSON.parse(fs.readFileSync(resultsFile, "utf8"));
    if (!a.round) throw new Error("annotate needs --app and --round");
    const e = data.entries.find((x) => key(x) === key(a));
    if (!e) throw new Error(`no entry for ${label(a)} in the ${a.round} round`);
    if (a.offline) e.offline = a.offline;
    if (a.offlineShort) e.offlineShort = a.offlineShort;
    if (a.note) e.note = a.note;
    if (a.excludeSync) {
      const r = e.runs?.[Number(a.run) - 1];
      if (!r) throw new Error(`--run ${a.run}: the entry has ${e.runs?.length ?? 0} runs`);
      r.syncExcluded = a.excludeSync;
      delete e.metrics.receivedMiB;
      Object.assign(e.metrics, summarize(e.runs));
    }
    fs.writeFileSync(resultsFile, `${JSON.stringify(data, null, 2)}\n`);
  },
  "app-size": async () => console.log(`${mib(duBytes(path.resolve(a.bundle)))} MiB`),
};
if (!commands[a.cmd]) {
  console.error("usage: compare-apps.mjs measure|steady|annotate|app-size [options]");
  process.exit(2);
}
commands[a.cmd]().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
