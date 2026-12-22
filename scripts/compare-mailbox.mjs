#!/usr/bin/env node
// Seeds and removes the synthetic test mailbox of the comparison with other mail
// apps (D107, D108; cards perf-05, perf-06). Synthetic messages only, with example.test
// addresses; nothing is sent: every message is placed with IMAP APPEND or, with
// --jmap, uploaded as a blob and placed with JMAP Email/import.
//
//   node scripts/compare-mailbox.mjs plan   [--count N] [--seed S] [--end YYYY-MM-DD] [--record]
//   node scripts/compare-mailbox.mjs seed   [--jmap] [--count N] [--seed S] [--end YYYY-MM-DD] [--pace MS] [--connections N]
//   node scripts/compare-mailbox.mjs status [--jmap] [--record]
//   node scripts/compare-mailbox.mjs clean  [--jmap]
//
// The server and the account come from the environment only, as for the opt-in
// tests. IMAP: NOMAILER_DEV_IMAP_HOST, NOMAILER_DEV_IMAP_PORT (default 993,
// implicit TLS), NOMAILER_DEV_IMAP_USER, NOMAILER_DEV_IMAP_PASSWORD. JMAP (--jmap):
// NOMAILER_DEV_URL (the session URL, or a base URL to which /.well-known/jmap is
// added), NOMAILER_DEV_USER, NOMAILER_DEV_PASSWORD. They are never printed. Output is
// counts, sizes and folder names of the seeded folders only. Both protocols produce
// the same messages for the same --seed, --count and --end, so a mailbox seeded over
// one can be checked and cleaned over the other.
//
// `seed` appends over --connections connections at once (default 4), each waiting
// for the server before its next message.
// `plan` prints what `seed` would append, without connecting; with --record it
// writes that description into docs/performance/comparison.json (not committed, D113). `seed` is resumable:
// a second run skips the messages whose Message-ID is already there. Every seeded message carries the header
// `X-NoMailer-Seed: perfcmp`; `clean` deletes exactly the messages with that header
// in every folder (wherever an app moved them) and then every `perfcmp` folder that
// is left empty. `status` counts them, and says how many messages the account holds
// in all and how much of its storage limit is used, if the server reports one. With
// --jmap, `seed` uploads over --connections uploads at once and imports in batches;
// `clean` destroys the seeded messages and then the empty `perfcmp` folders. On Gmail (`X-GM-EXT-1`) folders are labels and
// a message is deleted only from Trash, so `status` counts in All Mail and `clean`
// moves the seeded messages from All Mail to Trash and deletes them there. On Gmail,
// `status --record` writes what All Mail holds in all, seeded or not, into the results.
import fs from "node:fs";
import path from "node:path";
import tls from "node:tls";
import { fileURLToPath } from "node:url";

const TAG = "perfcmp";
const HEADER = "X-NoMailer-Seed";
// Folder, share of the messages. INBOX is the server's own and is never deleted.
const FOLDERS = [
  ["INBOX", 0.4],
  ["perfcmp Archive", 0.3],
  ["perfcmp Projects", 0.125],
  ["perfcmp Newsletters", 0.125],
  ["perfcmp Receipts", 0.05],
];
const SEEDED_FOLDERS = FOLDERS.map(([f]) => f).filter((f) => f !== "INBOX");
const ATTACHMENT_SHARE = 0.02;
const DAYS = 730;

// ---- arguments ------------------------------------------------------------

function parseArgs(argv) {
  const args = { cmd: argv[0], count: 10000, seed: 1, end: null, pace: 0, record: false, connections: 4, jmap: false };
  for (let i = 1; i < argv.length; i++) {
    const k = argv[i];
    const v = argv[i + 1];
    if (k === "--count") (args.count = Number(v)), i++;
    else if (k === "--seed") (args.seed = Number(v)), i++;
    else if (k === "--end") (args.end = v), i++;
    else if (k === "--pace") (args.pace = Number(v)), i++;
    else if (k === "--record") args.record = true;
    else if (k === "--jmap") args.jmap = true;
    else if (k === "--connections") (args.connections = Number(v)), i++;
    else throw new Error(`unknown argument ${k}`);
  }
  if (!["plan", "seed", "status", "clean"].includes(args.cmd)) {
    throw new Error("usage: compare-mailbox.mjs plan|seed|status|clean [options]");
  }
  if (!Number.isInteger(args.count) || args.count < 1) throw new Error("--count must be a positive integer");
  const end = args.end ? new Date(`${args.end}T12:00:00Z`) : new Date();
  if (Number.isNaN(end.getTime())) throw new Error("--end must be YYYY-MM-DD");
  args.endMs = Date.UTC(end.getUTCFullYear(), end.getUTCMonth(), end.getUTCDate(), 12);
  return args;
}

// ---- generator ------------------------------------------------------------

// mulberry32: small, fast and the same on every machine.
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = (
  "account agenda answer april budget build calendar change check client contract data " +
  "deadline design draft estimate feedback figure follow invoice issue launch list meeting " +
  "minutes note offer order plan project proposal quarter release report request review " +
  "schedule server shipment slide status summary support table team ticket timeline update " +
  "vendor version week workshop the a to of and for in on with this that we you will please " +
  "thanks regards next last about from after before today tomorrow monday friday"
).split(" ");
const PEOPLE = ["alex", "blake", "casey", "drew", "emery", "finley", "gray", "harper", "jordan", "kai",
  "logan", "morgan", "noel", "parker", "quinn", "reese", "rowan", "sage", "taylor", "avery"];
const LISTS = ["news", "digest", "updates", "weekly", "offers"];

function sentence(r, n) {
  const w = [];
  for (let i = 0; i < n; i++) w.push(WORDS[Math.floor(r() * WORDS.length)]);
  const s = w.join(" ");
  return s[0].toUpperCase() + s.slice(1) + ".";
}

/** Folder of each message index, deterministic and in proportion to the shares. */
function folderOf(index, count) {
  let edge = 0;
  const x = (index + 0.5) / count;
  for (const [f, share] of FOLDERS) {
    edge += share;
    if (x < edge) return f;
  }
  return FOLDERS[0][0];
}

function base64Lines(buf) {
  return buf.toString("base64").replace(/.{1,76}/g, "$&\r\n");
}

function attachmentBytes(r, size) {
  // Pseudo-random bytes do not compress, like the PDFs and pictures real mail carries.
  const buf = Buffer.allocUnsafe(size);
  for (let i = 0; i < size; i += 4) buf.writeUInt32LE(Math.floor(r() * 4294967296), i < size - 3 ? i : size - 4);
  return buf;
}

/** The message with this index: deterministic for (seed, count, end, index). */
function message(args, index) {
  const r = rng(args.seed * 1_000_003 + index * 7919);
  const folder = folderOf(index, args.count);
  // Spread over two years, newest index newest, with a little jitter.
  const ageDays = ((args.count - 1 - index) / args.count) * DAYS + r() * 0.5;
  const date = new Date(args.endMs - ageDays * 86_400_000 - Math.floor(r() * 36_000_000));
  const thread = Math.floor(index / 3);
  const inThread = index % 3;
  const peer = PEOPLE[thread % PEOPLE.length];
  const newsletter = folder === "perfcmp Newsletters";
  const receipt = folder === "perfcmp Receipts";
  const from = newsletter
    ? `${LISTS[thread % LISTS.length]}@lists.example.test`
    : receipt
      ? "billing@shop.example.test"
      : `${peer}@example.test`;
  const subject0 = newsletter
    ? `Weekly ${WORDS[thread % WORDS.length]} digest ${thread}`
    : receipt
      ? `Your receipt ${100000 + index}`
      : `${sentence(r, 4).slice(0, -1)} (${thread})`;
  const subject = inThread > 0 && !newsletter && !receipt ? `Re: ${subject0}` : subject0;
  // Body size: log-uniform 5 to 50 KB of text; a few messages carry an attachment
  // of 100 KB to 2 MB, log-uniform.
  const bodyBytes = Math.floor(5000 * Math.pow(10, r()));
  const hasAttachment = r() < ATTACHMENT_SHARE;
  const attSize = hasAttachment ? Math.floor(100_000 * Math.pow(20, r())) : 0;
  const paras = [];
  let len = 0;
  while (len < bodyBytes / 2) {
    const p = Array.from({ length: 3 + Math.floor(r() * 4) }, () => sentence(r, 8 + Math.floor(r() * 10))).join(" ");
    paras.push(p);
    len += p.length;
  }
  const text = paras.join("\r\n\r\n");
  const html = `<html><body>${paras.map((p) => `<p style="margin:0 0 12px 0;font-family:Arial,sans-serif">${p}</p>`).join("\r\n")}</body></html>`;
  const id = (n) => `<${TAG}-${args.seed}-${n}@example.test>`;
  const seen = r() < 0.67 || date.getTime() < args.endMs - 30 * 86_400_000;
  const flagged = r() < 0.02;
  const alt = `alt-${args.seed}-${index}`;
  const mixed = `mix-${args.seed}-${index}`;
  const headers = [
    `From: ${from}`,
    `To: tester@example.test`,
    `Subject: ${subject}`,
    `Date: ${date.toUTCString().replace("GMT", "+0000")}`,
    `Message-ID: ${id(index)}`,
    ...(inThread > 0 ? [`In-Reply-To: ${id(index - 1)}`, `References: ${id(index - inThread)}${inThread > 1 ? ` ${id(index - 1)}` : ""}`] : []),
    `${HEADER}: ${TAG}`,
    "MIME-Version: 1.0",
  ];
  const altPart =
    `--${alt}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n${text}\r\n` +
    `--${alt}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n${html}\r\n--${alt}--\r\n`;
  let body;
  if (hasAttachment) {
    const att = attachmentBytes(r, attSize);
    headers.push(`Content-Type: multipart/mixed; boundary="${mixed}"`);
    body =
      `--${mixed}\r\nContent-Type: multipart/alternative; boundary="${alt}"\r\n\r\n${altPart}` +
      `--${mixed}\r\nContent-Type: application/pdf; name="document-${index}.pdf"\r\n` +
      `Content-Disposition: attachment; filename="document-${index}.pdf"\r\nContent-Transfer-Encoding: base64\r\n\r\n` +
      `${base64Lines(att)}--${mixed}--\r\n`;
  } else {
    headers.push(`Content-Type: multipart/alternative; boundary="${alt}"`);
    body = altPart;
  }
  const raw = Buffer.from(`${headers.join("\r\n")}\r\n\r\n${body}`, "utf8");
  const flags = [seen ? "\\Seen" : null, flagged ? "\\Flagged" : null].filter(Boolean);
  return { folder, raw, date, flags, hasAttachment };
}

// ---- a small IMAP client --------------------------------------------------

class Imap {
  constructor(socket) {
    this.socket = socket;
    this.buf = Buffer.alloc(0);
    this.pending = []; // { tag, lines, resolve, reject }
    this.n = 0;
    this.greeting = null;
    this.caps = new Set();
    this.waitingContinuation = null;
    socket.on("data", (d) => this.onData(d));
    socket.on("error", (e) => this.fail(e));
    socket.on("close", () => this.fail(new Error("connection closed")));
  }

  static connect() {
    const host = process.env.NOMAILER_DEV_IMAP_HOST;
    const port = Number(process.env.NOMAILER_DEV_IMAP_PORT || 993);
    if (!host || !process.env.NOMAILER_DEV_IMAP_USER || !process.env.NOMAILER_DEV_IMAP_PASSWORD) {
      throw new Error("set NOMAILER_DEV_IMAP_HOST, NOMAILER_DEV_IMAP_USER and NOMAILER_DEV_IMAP_PASSWORD");
    }
    return new Promise((resolve, reject) => {
      const socket = tls.connect({ host, port, servername: host }, () => {
        const c = new Imap(socket);
        c.greeting = { resolve, reject, client: c };
      });
      socket.once("error", reject);
    });
  }

  fail(e) {
    for (const p of this.pending) p.reject(e);
    this.pending = [];
    if (this.greeting) this.greeting.reject(e), (this.greeting = null);
  }

  onData(d) {
    this.buf = Buffer.concat([this.buf, d]);
    for (;;) {
      const line = this.readLine();
      if (line === null) return;
      this.onLine(line);
    }
  }

  // One logical line; a literal {n} at the end of a line is read into the line.
  readLine() {
    let pos = 0;
    let out = "";
    for (;;) {
      const nl = this.buf.indexOf("\r\n", pos);
      if (nl < 0) return null;
      const part = this.buf.toString("utf8", pos, nl);
      const m = /\{(\d+)\+?\}$/.exec(part);
      if (!m) {
        out += part;
        this.buf = this.buf.subarray(nl + 2);
        return out;
      }
      const n = Number(m[1]);
      if (this.buf.length < nl + 2 + n) return null;
      out += part + this.buf.toString("utf8", nl + 2, nl + 2 + n);
      pos = nl + 2 + n;
    }
  }

  onLine(line) {
    if (this.greeting) {
      const g = this.greeting;
      this.greeting = null;
      if (line.startsWith("* OK")) g.resolve(g.client);
      else g.reject(new Error("server refused the connection"));
      return;
    }
    if (line.startsWith("+")) {
      const w = this.waitingContinuation;
      this.waitingContinuation = null;
      if (w) w();
      return;
    }
    const head = this.pending[0];
    if (!head) return;
    if (line.startsWith("* ")) {
      head.lines.push(line);
      return;
    }
    const sp = line.indexOf(" ");
    const tag = line.slice(0, sp);
    const idx = this.pending.findIndex((p) => p.tag === tag);
    if (idx < 0) return;
    const [p] = this.pending.splice(idx, 1);
    const status = line.slice(sp + 1);
    if (status.startsWith("OK")) p.resolve({ lines: p.lines, status });
    else p.reject(new Error(`IMAP ${p.verb}: ${status.replace(/[\r\n]/g, " ").slice(0, 200)}`));
  }

  /** Sends a command; `literal` (a Buffer) is sent after the text as a literal. */
  cmd(text, literal) {
    const tag = `c${++this.n}`;
    const verb = text.split(" ")[0];
    const done = new Promise((resolve, reject) => this.pending.push({ tag, verb, lines: [], resolve, reject }));
    if (!literal) {
      this.socket.write(`${tag} ${text}\r\n`);
    } else if (this.caps.has("LITERAL+")) {
      this.socket.write(`${tag} ${text} {${literal.length}+}\r\n`);
      this.socket.write(literal);
      this.socket.write("\r\n");
    } else {
      this.waitingContinuation = () => {
        this.socket.write(literal);
        this.socket.write("\r\n");
      };
      this.socket.write(`${tag} ${text} {${literal.length}}\r\n`);
    }
    return done;
  }

  async login() {
    const cap = await this.cmd("CAPABILITY");
    this.setCaps(cap.lines);
    const res = await this.cmd(
      `LOGIN ${quote(process.env.NOMAILER_DEV_IMAP_USER)} ${quote(process.env.NOMAILER_DEV_IMAP_PASSWORD)}`,
    );
    const m = /\[CAPABILITY ([^\]]+)\]/.exec(res.status);
    if (m) this.caps = new Set(m[1].split(" ").map((c) => c.toUpperCase()));
    else this.setCaps((await this.cmd("CAPABILITY")).lines);
  }

  setCaps(lines) {
    const l = lines.find((x) => x.startsWith("* CAPABILITY "));
    if (l) this.caps = new Set(l.slice(13).split(" ").map((c) => c.toUpperCase()));
  }

  async folders() {
    const res = await this.cmd('LIST "" "*"');
    return res.lines
      .map((l) => /^\* LIST \(([^)]*)\) (?:"[^"]*"|NIL) (.*)$/.exec(l))
      .filter(Boolean)
      .map((m) => ({ flags: m[1], name: unquote(m[2]) }));
  }

  async seededUids(folder) {
    await this.cmd(`SELECT ${quote(folder)}`);
    const res = await this.cmd(`UID SEARCH HEADER ${HEADER} ${TAG}`);
    const l = res.lines.find((x) => x.startsWith("* SEARCH"));
    return l ? l.slice(8).trim().split(/\s+/).filter(Boolean) : [];
  }

  async logout() {
    await this.cmd("LOGOUT").catch(() => {});
    this.socket.end();
  }
}

function quote(s) {
  return `"${String(s).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}
function unquote(s) {
  return s.startsWith('"') ? s.slice(1, -1).replace(/\\(.)/g, "$1") : s;
}

function imapDate(d) {
  const mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getUTCMonth()];
  const p = (n) => String(n).padStart(2, "0");
  return `"${p(d.getUTCDate())}-${mon}-${d.getUTCFullYear()} ${p(d.getUTCHours())}:${p(d.getUTCMinutes())}:${p(d.getUTCSeconds())} +0000"`;
}

const mb = (n) => `${(n / 1048576).toFixed(1)} MB`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- JMAP ------------------------------------------------------------------

const JMAP_USING = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"];
const QUOTA_CAP = "urn:ietf:params:jmap:quota";

class Jmap {
  static async connect() {
    const url = process.env.NOMAILER_DEV_URL;
    const user = process.env.NOMAILER_DEV_USER;
    const password = process.env.NOMAILER_DEV_PASSWORD;
    if (!url || !user || !password) throw new Error("set NOMAILER_DEV_URL, NOMAILER_DEV_USER and NOMAILER_DEV_PASSWORD");
    const c = new Jmap();
    c.auth = `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`;
    const sessionUrl = /\/\.well-known\/jmap|\/jmap/.test(new URL(url).pathname) ? url : `${url.replace(/\/$/, "")}/.well-known/jmap`;
    const res = await fetch(sessionUrl, { headers: { authorization: c.auth } });
    if (!res.ok) throw new Error(`JMAP session: HTTP ${res.status}`);
    c.session = await res.json();
    c.accountId = c.session.primaryAccounts["urn:ietf:params:jmap:mail"];
    if (!c.accountId) throw new Error("the JMAP session names no mail account");
    // The session's URLs may name the server's own host; resolve them against the session URL.
    c.apiUrl = new URL(c.session.apiUrl, res.url).href;
    c.uploadUrl = new URL(c.session.uploadUrl.replace("{accountId}", encodeURIComponent(c.accountId)), res.url).href;
    const core = c.session.capabilities["urn:ietf:params:jmap:core"] ?? {};
    c.maxGet = Math.min(500, core.maxObjectsInGet ?? 500);
    c.maxSet = Math.min(100, core.maxObjectsInSet ?? 100);
    c.maxUploads = core.maxConcurrentUpload ?? 4;
    c.hasQuota = Boolean(c.session.capabilities[QUOTA_CAP]);
    return c;
  }

  /** Sends method calls; returns their responses in order, failing on any error response. */
  async call(calls, using = JMAP_USING) {
    for (let attempt = 0; ; attempt++) {
      const res = await fetch(this.apiUrl, {
        method: "POST",
        headers: { authorization: this.auth, "content-type": "application/json" },
        body: JSON.stringify({ using, methodCalls: calls.map((c, i) => [c[0], { accountId: this.accountId, ...c[1] }, `c${i}`]) }),
      });
      if ((res.status === 429 || res.status >= 500) && attempt < 5) {
        console.log(`retry after HTTP ${res.status}`);
        await sleep(5000 * 2 ** attempt);
        continue;
      }
      if (!res.ok) throw new Error(`JMAP: HTTP ${res.status}`);
      const out = (await res.json()).methodResponses;
      for (const [name, body] of out) if (name === "error") throw new Error(`JMAP ${body.type}${body.description ? `: ${body.description.slice(0, 200)}` : ""}`);
      return out.map(([, body]) => body);
    }
  }

  async upload(raw) {
    for (let attempt = 0; ; attempt++) {
      const res = await fetch(this.uploadUrl, { method: "POST", headers: { authorization: this.auth, "content-type": "message/rfc822" }, body: raw });
      if (res.ok) return (await res.json()).blobId;
      // A server may count uploads against a quota for a while after they are used
      // (Stalwart: 1000 files or 50 MB until they expire); wait for it, as long as it takes.
      if (res.status === 429 && /quota/i.test(await res.text())) {
        if (!this.quotaWait) console.log("the server's upload quota is used up; waiting for it, checking every 2 minutes");
        this.quotaWait = (this.quotaWait ?? 0) + 1;
        await sleep(120000);
        attempt = -1;
        continue;
      }
      if (this.quotaWait) {
        console.log(`upload quota free again after ${this.quotaWait * 2} minutes`);
        this.quotaWait = 0;
      }
      if ((res.status === 429 || res.status >= 500) && attempt < 5) {
        console.log(`upload retry after HTTP ${res.status}`);
        await sleep(5000 * 2 ** attempt);
        continue;
      }
      throw new Error(`JMAP upload: HTTP ${res.status}`);
    }
  }

  async mailboxes() {
    const [r] = await this.call([["Mailbox/get", { properties: ["name", "role", "parentId", "totalEmails"] }]]);
    return r.list;
  }

  /** Ids of every email matching the filter, a page at a time. */
  async queryAll(filter) {
    const ids = [];
    for (;;) {
      const [r] = await this.call([["Email/query", { filter, position: ids.length, limit: this.maxGet }]]);
      ids.push(...r.ids);
      if (r.ids.length === 0 || r.ids.length < this.maxGet) return ids;
    }
  }

  /** Total size in bytes of every email matching the filter. */
  async size(filter) {
    const ids = await this.queryAll(filter);
    let bytes = 0;
    for (let i = 0; i < ids.length; i += this.maxGet) {
      const [r] = await this.call([["Email/get", { ids: ids.slice(i, i + this.maxGet), properties: ["size"] }]]);
      for (const e of r.list) bytes += e.size;
    }
    return bytes;
  }

  /** "storage used X MB of Y MB", as the IMAP variant says it. */
  async quota() {
    if (!this.hasQuota) return "the server offers no JMAP quota";
    const [r] = await this.call([["Quota/get", { ids: null }]], ["urn:ietf:params:jmap:core", QUOTA_CAP]);
    const q = r.list.find((x) => x.resourceType === "octets" && (x.types ?? []).includes("Mail")) ?? r.list.find((x) => x.resourceType === "octets");
    if (!q) return "no storage limit reported";
    return `storage used ${Math.round(q.used / 1048576)} MB of ${q.hardLimit ? `${Math.round(q.hardLimit / 1048576)} MB` : "no limit"}`;
  }
}

/**
 * The seeded messages of the account: every message whose header HEADER is TAG, with
 * its Message-ID and folders. Read from every message's header rather than with an
 * Email/query header filter, which not every server answers for a header of its own
 * (Stalwart 1.1 matches none).
 */
async function seededEmails(c) {
  const ids = await c.queryAll({});
  const out = [];
  const prop = `header:${HEADER}:asText`;
  for (let i = 0; i < ids.length; i += c.maxGet) {
    const [r] = await c.call([["Email/get", { ids: ids.slice(i, i + c.maxGet), properties: ["messageId", "mailboxIds", prop] }]]);
    for (const e of r.list) if ((e[prop] ?? "").trim() === TAG) out.push({ id: e.id, messageIds: e.messageId ?? [], mailboxIds: Object.keys(e.mailboxIds ?? {}) });
  }
  return { all: ids.length, seeded: out };
}

/** Mailbox ids of the seeded folders by name, creating the missing ones when `create`. */
async function jmapFolders(c, create) {
  const list = await c.mailboxes();
  const ids = new Map();
  const inbox = list.find((m) => m.role === "inbox");
  if (!inbox) throw new Error("the account has no Inbox");
  ids.set("INBOX", inbox.id);
  const missing = [];
  for (const f of SEEDED_FOLDERS) {
    const m = list.find((x) => x.name === f && !x.parentId);
    if (m) ids.set(f, m.id);
    else missing.push(f);
  }
  if (missing.length && create) {
    const [r] = await c.call([["Mailbox/set", { create: Object.fromEntries(missing.map((f, i) => [`f${i}`, { name: f, parentId: null }])) }]]);
    missing.forEach((f, i) => {
      const made = r.created?.[`f${i}`];
      if (!made) throw new Error(`could not create the folder ${f}`);
      ids.set(f, made.id);
    });
  }
  return { ids, list };
}

async function jmapStatus(args) {
  const c = await Jmap.connect();
  const q = await c.quota();
  console.log(`quota: ${q}`);
  const { all: total, seeded: list } = await seededEmails(c);
  const seeded = list.length;
  const bytes = await c.size({});
  console.log(`the account holds ${total} messages (${mb(bytes)}), ${seeded} of them seeded`);
  const mailboxes = await c.mailboxes();
  console.log(`${mailboxes.length} folders; the largest hold ${mailboxes.map((m) => m.totalEmails).sort((x, y) => y - x).slice(0, 5).join(", ")} messages`);
  const { ids } = await jmapFolders(c, false);
  for (const [f, id] of ids) console.log(`${f}: ${list.filter((e) => e.mailboxIds.includes(id)).length} seeded messages`);
  const known = new Set(ids.values());
  const elsewhere = list.filter((e) => !e.mailboxIds.some((m) => known.has(m))).length;
  if (elsewhere) console.log(`(other folders of the account): ${elsewhere} seeded messages`);
  if (args.record) {
    const used = /used (\d+) MB/.exec(q);
    recordMailbox({
      provider: "Stalwart",
      protocol: "JMAP",
      serverMessages: total,
      serverMiB: Math.round((bytes / 1048576) * 10) / 10,
      serverFolders: mailboxes.length,
      seededOnServer: seeded,
      heldBeforeSeeding: total - seeded,
      serverUsedMB: used ? Number(used[1]) : null,
    });
  }
}

async function jmapSeed(args) {
  plan(args);
  const c = await Jmap.connect();
  console.log(`quota: ${await c.quota()}`);
  const { ids: folders } = await jmapFolders(c, true);
  const have = new Set();
  for (const e of (await seededEmails(c)).seeded) for (const id of e.messageIds) have.add(`<${id}>`);
  const todo = [];
  for (let i = 0; i < args.count; i++) if (!have.has(`<${TAG}-${args.seed}-${i}@example.test>`)) todo.push(i);
  const conns = Math.min(args.connections, c.maxUploads);
  console.log(`${have.size} already there, ${todo.length} to import, uploading over ${conns} connections`);
  const t0 = Date.now();
  let imported = 0;
  let bytes = 0;
  // Batches of c.maxSet messages: upload them in parallel, then one Email/import.
  for (let b = 0; b < todo.length; b += c.maxSet) {
    const batch = todo.slice(b, b + c.maxSet).map((i) => ({ i, m: message(args, i) }));
    let next = 0;
    const worker = async () => {
      while (next < batch.length) {
        const x = batch[next++];
        x.blobId = await c.upload(x.m.raw);
      }
    };
    await Promise.all(Array.from({ length: conns }, worker));
    const emails = Object.fromEntries(
      batch.map(({ i, m, blobId }) => [
        `m${i}`,
        {
          blobId,
          mailboxIds: { [folders.get(m.folder)]: true },
          keywords: Object.fromEntries(m.flags.map((f) => [f === "\\Seen" ? "$seen" : "$flagged", true])),
          receivedAt: m.date.toISOString().replace(/\.\d{3}Z$/, "Z"),
        },
      ]),
    );
    const [r] = await c.call([["Email/import", { emails }]]);
    const failed = Object.entries(r.notCreated ?? {});
    if (failed.length) throw new Error(`Email/import refused ${failed.length} messages: ${failed[0][1].type}`);
    imported += batch.length;
    bytes += batch.reduce((s, x) => s + x.m.raw.length, 0);
    if (imported % 500 < c.maxSet) console.log(`imported ${imported} (${mb(bytes)}) in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
    if (args.pace) await sleep(args.pace);
  }
  console.log(`done: imported ${imported} messages (${mb(bytes)}) in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
  console.log(`quota: ${await c.quota()}`);
}

async function jmapClean() {
  const c = await Jmap.connect();
  const ids = (await seededEmails(c)).seeded.map((e) => e.id);
  let destroyed = 0;
  for (let i = 0; i < ids.length; i += c.maxSet) {
    const [r] = await c.call([["Email/set", { destroy: ids.slice(i, i + c.maxSet) }]]);
    destroyed += (r.destroyed ?? []).length;
    const failed = Object.keys(r.notDestroyed ?? {}).length;
    if (failed) throw new Error(`Email/set could not destroy ${failed} messages`);
  }
  console.log(`deleted ${destroyed} seeded messages`);
  for (const m of await c.mailboxes()) {
    if (!m.name.startsWith(`${TAG} `) || m.parentId) continue;
    if (m.totalEmails === 0) {
      await c.call([["Mailbox/set", { destroy: [m.id], onDestroyRemoveEmails: false }]]);
      console.log(`deleted folder ${m.name}`);
    } else {
      console.log(`kept folder ${m.name}: it holds ${m.totalEmails} messages that were not seeded`);
    }
  }
}

// ---- commands -------------------------------------------------------------

function plan(args) {
  const per = new Map(FOLDERS.map(([f]) => [f, { count: 0, bytes: 0 }]));
  let attachments = 0;
  for (let i = 0; i < args.count; i++) {
    const m = message(args, i);
    const p = per.get(m.folder);
    p.count++;
    p.bytes += m.raw.length;
    if (m.hasAttachment) attachments++;
  }
  let total = 0;
  for (const [f, p] of per) {
    console.log(`${f.padEnd(22)} ${String(p.count).padStart(6)} messages  ${mb(p.bytes)}`);
    total += p.bytes;
  }
  console.log(`total ${args.count} messages, ${attachments} with an attachment, ${mb(total)}`);
  if (args.record) {
    recordMailbox({
      generator: `scripts/compare-mailbox.mjs seed --count ${args.count} --seed ${args.seed}`,
      messages: args.count,
      withAttachment: attachments,
      sizeMiB: Math.round((total / 1048576) * 10) / 10,
      spanDays: DAYS,
      newest: new Date(args.endMs).toISOString().slice(0, 10),
      folders: [...per].map(([name, p]) => ({ name, messages: p.count })),
    });
  }
  return total;
}

/** Merges fields into the `mailbox` of docs/performance/comparison.json. */
function recordMailbox(fields) {
  const file = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../docs/performance/comparison.json");
  const data = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, "utf8")) : { entries: [] };
  data.mailbox = { ...(data.mailbox ?? {}), ...fields, recorded: new Date().toISOString().slice(0, 10) };
  fs.writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`);
  console.log(`recorded the mailbox in ${path.relative(process.cwd(), file)}`);
}

async function quota(c) {
  if (!c.caps.has("QUOTA")) return "the server offers no QUOTA extension";
  const res = await c.cmd("GETQUOTAROOT INBOX").catch(() => null);
  const l = res?.lines.find((x) => x.startsWith("* QUOTA ") && /STORAGE/.test(x));
  if (!l) return "no storage limit reported";
  const m = /STORAGE (\d+) (\d+)/.exec(l);
  return m ? `storage used ${(Number(m[1]) / 1024).toFixed(0)} MB of ${(Number(m[2]) / 1024).toFixed(0)} MB` : "unreadable";
}

async function connect() {
  const c = await Imap.connect();
  await c.login();
  return c;
}

/** Message-IDs of the seeded messages already in a folder, so a second run resumes. */
async function seededIds(c, folder) {
  const uids = await c.seededUids(folder);
  const ids = new Set();
  for (let i = 0; i < uids.length; i += 500) {
    const res = await c.cmd(`UID FETCH ${uids.slice(i, i + 500).join(",")} (BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])`);
    for (const l of res.lines) {
      const m = /Message-ID:\s*(<[^>]+>)/i.exec(l);
      if (m) ids.add(m[1]);
    }
  }
  return ids;
}

async function runSeed(args) {
  plan(args);
  const c = await connect();
  console.log(`quota: ${await quota(c)}`);
  const existing = new Set((await c.folders()).map((f) => f.name));
  for (const f of SEEDED_FOLDERS) if (!existing.has(f)) await c.cmd(`CREATE ${quote(f)}`);
  const have = new Set();
  for (const [f] of FOLDERS) for (const id of await seededIds(c, f)) have.add(id);
  await c.cmd("CLOSE").catch(() => {});
  const todo = [];
  for (let i = 0; i < args.count; i++) if (!have.has(`<${TAG}-${args.seed}-${i}@example.test>`)) todo.push(i);
  console.log(`${have.size} already there, ${todo.length} to append over ${args.connections} connections`);
  // A server without LITERAL+ (Gmail) needs a round trip before each message, so a few
  // connections work in parallel, each taking the next message from one list.
  const t0 = Date.now();
  let appended = 0;
  let bytes = 0;
  let next = 0;
  let retries = 0;
  const worker = async (first) => {
    let conn = first;
    while (next < todo.length) {
      const m = message(args, todo[next++]);
      const flags = m.flags.length ? ` (${m.flags.join(" ")})` : "";
      // A busy server (Gmail answers "NO System Error") is given time and asked again;
      // a dropped connection is opened again.
      for (let attempt = 0; ; attempt++) {
        try {
          await conn.cmd(`APPEND ${quote(m.folder)}${flags} ${imapDate(m.date)}`, m.raw);
          break;
        } catch (e) {
          if (attempt >= 5) throw e;
          retries++;
          console.log(`retry after: ${e.message.slice(0, 80)}`);
          await sleep(5000 * 2 ** attempt);
          if (/closed|ECONN|EPIPE|socket/i.test(e.message)) conn = await connect();
        }
      }
      appended++;
      bytes += m.raw.length;
      if (appended % 500 === 0) console.log(`appended ${appended} (${mb(bytes)}) in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
      if (args.pace) await sleep(args.pace);
    }
  };
  const conns = [c];
  for (let i = 1; i < args.connections; i++) conns.push(await connect());
  await Promise.all(conns.map(worker));
  console.log(`done: appended ${appended} messages (${mb(bytes)}) in ${((Date.now() - t0) / 1000).toFixed(0)} s, ${retries} retries`);
  console.log(`quota: ${await quota(c)}`);
  for (const k of conns) await k.logout();
}

/** The folder with a special-use attribute, such as \\All or \\Trash. */
function special(folders, attr) {
  return folders.find((f) => new RegExp(`\\\\${attr}\\b`, "i").test(f.flags))?.name;
}

async function status() {
  const c = await connect();
  console.log(`quota: ${await quota(c)}`);
  let total = 0;
  if (c.caps.has("X-GM-EXT-1")) {
    const folders = await c.folders();
    const all = special(folders, "All");
    const st = await c.cmd(`STATUS ${quote(all)} (MESSAGES)`);
    const n = (await c.seededUids(all)).length;
    const totalAll = Number(/MESSAGES (\d+)/.exec(st.lines.join(" "))?.[1]);
    console.log(`All Mail: ${n} seeded messages of ${totalAll}`);
    if (args.record) {
      const q = /used (\d+) MB/.exec(await quota(c));
      recordMailbox({ provider: "Gmail", serverMessages: totalAll, seededOnServer: n, serverUsedMB: q ? Number(q[1]) : null });
    }
    for (const f of folders) if (f.name.startsWith(TAG)) console.log(`${f.name}: ${(await c.seededUids(f.name)).length}`);
    await c.logout();
    return;
  }
  for (const f of await c.folders()) {
    if (/\\Noselect/i.test(f.flags)) continue;
    const n = (await c.seededUids(f.name)).length;
    if (n || SEEDED_FOLDERS.includes(f.name)) console.log(`${f.name.startsWith(TAG) ? f.name : "(a folder of the account)"}: ${n} seeded messages`);
    total += n;
  }
  console.log(`total seeded messages: ${total}`);
  await c.logout();
}

async function cleanGmail(c, folders) {
  const all = special(folders, "All");
  const trash = special(folders, "Trash");
  if (!all || !trash || !c.caps.has("MOVE") || !c.caps.has("UIDPLUS")) throw new Error("Gmail without All Mail, Trash, MOVE or UIDPLUS");
  const uids = await c.seededUids(all);
  for (let i = 0; i < uids.length; i += 500) await c.cmd(`UID MOVE ${uids.slice(i, i + 500).join(",")} ${quote(trash)}`);
  await c.cmd("CLOSE").catch(() => {});
  const inTrash = await c.seededUids(trash);
  for (let i = 0; i < inTrash.length; i += 500) {
    const set = inTrash.slice(i, i + 500).join(",");
    await c.cmd(`UID STORE ${set} +FLAGS.SILENT (\\Deleted)`);
    await c.cmd(`UID EXPUNGE ${set}`);
  }
  await c.cmd("CLOSE").catch(() => {});
  return Math.max(uids.length, inTrash.length);
}

async function clean() {
  const c = await connect();
  let total = 0;
  const folders = await c.folders();
  if (c.caps.has("X-GM-EXT-1")) total = await cleanGmail(c, folders);
  else for (const f of folders) {
    if (/\\Noselect/i.test(f.flags)) continue;
    const uids = await c.seededUids(f.name);
    for (let i = 0; i < uids.length; i += 500) {
      const set = uids.slice(i, i + 500).join(",");
      await c.cmd(`UID STORE ${set} +FLAGS.SILENT (\\Deleted)`);
      if (c.caps.has("UIDPLUS")) await c.cmd(`UID EXPUNGE ${set}`);
    }
    if (uids.length && !c.caps.has("UIDPLUS")) await c.cmd("EXPUNGE");
    total += uids.length;
    await c.cmd("CLOSE").catch(() => {});
  }
  console.log(`deleted ${total} seeded messages`);
  for (const f of folders.map((x) => x.name).filter((n) => n.startsWith(`${TAG} `))) {
    const st = await c.cmd(`STATUS ${quote(f)} (MESSAGES)`);
    const n = Number(/MESSAGES (\d+)/.exec(st.lines.join(" "))?.[1] ?? -1);
    if (n === 0) {
      await c.cmd(`DELETE ${quote(f)}`);
      console.log(`deleted folder ${f}`);
    } else {
      console.log(`kept folder ${f}: it holds ${n} messages that were not seeded`);
    }
  }
  await c.logout();
}

const args = parseArgs(process.argv.slice(2));
const run = args.jmap
  ? { plan: async () => plan(args), seed: () => jmapSeed(args), status: () => jmapStatus(args), clean: jmapClean }[args.cmd]
  : { plan: async () => plan(args), seed: () => runSeed(args), status, clean }[args.cmd];
run().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
