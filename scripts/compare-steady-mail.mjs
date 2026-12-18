// The test messages of the steady-use measurements (D110, card perf-10): a second test
// account on the same JMAP server sends synthetic messages (example.test subjects and
// bodies only) to the measured account. Used by `compare-apps.mjs steady`; it can also
// be run on its own to remove what a stopped run left behind:
//
//   node scripts/compare-steady-mail.mjs clean
//   node scripts/compare-steady-mail.mjs send [--count 1]      (one probe message, for checking the setup)
//
// The server and both accounts come from the environment only, never printed:
// NOMAILER_DEV_URL, the measured account in NOMAILER_DEV_USER / NOMAILER_DEV_PASSWORD, the
// sender in NOMAILER_DEV_USER2 / NOMAILER_DEV_PASSWORD2. Mail goes only between these two
// accounts. Every message carries the header `X-NoMailer-Steady: perf10` and a subject
// that starts with SUBJECT_PREFIX; `clean` destroys exactly the messages that have both,
// in every folder of both accounts (the sender's copy included), and nothing else.
import { fileURLToPath } from "node:url";

export const TAG = "perf10";
export const HEADER = "X-NoMailer-Steady";
export const SUBJECT_PREFIX = "Steady-use probe";
const USING = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail", "urn:ietf:params:jmap:submission"];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export class Jmap {
  /** Signs in with the accounts named by two environment variables. */
  static async connect(userVar, passwordVar) {
    const url = process.env.NOMAILER_DEV_URL;
    const user = process.env[userVar];
    const password = process.env[passwordVar];
    if (!url || !user || !password) throw new Error(`set NOMAILER_DEV_URL, ${userVar} and ${passwordVar}`);
    const c = new Jmap();
    c.auth = `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`;
    const sessionUrl = /\/\.well-known\/jmap|\/jmap/.test(new URL(url).pathname) ? url : `${url.replace(/\/$/, "")}/.well-known/jmap`;
    const res = await fetch(sessionUrl, { headers: { authorization: c.auth } });
    if (!res.ok) throw new Error(`JMAP session of ${userVar}: HTTP ${res.status}`);
    c.session = await res.json();
    c.accountId = c.session.primaryAccounts["urn:ietf:params:jmap:mail"];
    if (!c.accountId) throw new Error("the JMAP session names no mail account");
    c.apiUrl = new URL(c.session.apiUrl, res.url).href;
    const core = c.session.capabilities["urn:ietf:params:jmap:core"] ?? {};
    c.maxGet = Math.min(500, core.maxObjectsInGet ?? 500);
    c.maxSet = Math.min(100, core.maxObjectsInSet ?? 100);
    return c;
  }

  async call(calls) {
    for (let attempt = 0; ; attempt++) {
      const res = await fetch(this.apiUrl, {
        method: "POST",
        headers: { authorization: this.auth, "content-type": "application/json" },
        body: JSON.stringify({ using: USING, methodCalls: calls.map((c, i) => [c[0], { accountId: this.accountId, ...c[1] }, c[2] ?? `c${i}`]) }),
      });
      if ((res.status === 429 || res.status >= 500) && attempt < 4) {
        await sleep(3000 * 2 ** attempt);
        continue;
      }
      if (!res.ok) throw new Error(`JMAP: HTTP ${res.status}`);
      const out = (await res.json()).methodResponses;
      for (const [name, body] of out) if (name === "error") throw new Error(`JMAP ${body.type}${body.description ? `: ${body.description.slice(0, 200)}` : ""}`);
      return out.map(([, body]) => body);
    }
  }

  /** The address of the account's own identity, which is the address mail to the account uses. */
  async identity() {
    const [r] = await this.call([["Identity/get", { ids: null }]]);
    const own = r.list.find((i) => i.email && i.email.toLowerCase() === (this.session.username ?? "").toLowerCase()) ?? r.list[0];
    if (!own?.email) throw new Error("the account has no identity with an address");
    return { id: own.id, email: own.email };
  }

  async mailboxId(role) {
    const [r] = await this.call([["Mailbox/get", { properties: ["role"] }]]);
    const m = r.list.find((x) => x.role === role);
    if (!m) throw new Error(`the account has no ${role} folder`);
    return m.id;
  }
}

/** The body of probe message `n` of run `run`: synthetic text, nothing else. */
function body(run, n) {
  return `Synthetic message ${n} of steady-use run ${run}.\r\nIt carries no real content and is deleted when the run ends.\r\nexample.test\r\n`;
}

/**
 * Sends probe message `n` from `sender` to `toAddress`. Returns the time (ms since the
 * epoch) at which the server answered the submission, which is the "end of the
 * submission" of D110, and the time the request began.
 */
export async function sendProbe(sender, from, toAddress, run, n) {
  const drafts = (sender.draftsId ??= await sender.mailboxId("drafts"));
  const stamp = `${Date.now().toString(36)}-${n}`;
  const began = Date.now();
  const [, sub] = await sender.call([
    [
      "Email/set",
      {
        create: {
          m: {
            mailboxIds: { [drafts]: true },
            keywords: { $draft: true },
            from: [{ email: from.email }],
            to: [{ email: toAddress }],
            messageId: [`probe-${stamp}@example.test`],
            subject: `${SUBJECT_PREFIX} ${run}-${n} example.test`,
            [`header:${HEADER}:asText`]: TAG,
            bodyStructure: { partId: "t", type: "text/plain" },
            bodyValues: { t: { value: body(run, n) } },
          },
        },
      },
    ],
    [
      "EmailSubmission/set",
      {
        create: { s: { identityId: from.id, emailId: "#m" } },
        onSuccessUpdateEmail: { "#s": { "keywords/$draft": null, "keywords/$seen": true } },
      },
    ],
  ]);
  const ended = Date.now();
  if (!sub.created?.s) throw new Error(`the submission was refused: ${sub.notCreated?.s?.type ?? "unknown"}`);
  return { began, ended };
}

/**
 * Destroys the probe messages of the account: those whose subject starts with
 * SUBJECT_PREFIX and whose header HEADER is TAG, in every folder. Returns the count.
 */
export async function cleanProbes(c) {
  let destroyed = 0;
  for (;;) {
    const [q] = await c.call([["Email/query", { filter: { subject: SUBJECT_PREFIX }, limit: c.maxGet }]]);
    if (q.ids.length === 0) return destroyed;
    const prop = `header:${HEADER}:asText`;
    const [g] = await c.call([["Email/get", { ids: q.ids, properties: ["subject", prop] }]]);
    const mine = g.list.filter((e) => String(e[prop] ?? "").trim() === TAG && String(e.subject ?? "").startsWith(SUBJECT_PREFIX)).map((e) => e.id);
    if (mine.length === 0) return destroyed;
    for (let i = 0; i < mine.length; i += c.maxSet) {
      const [r] = await c.call([["Email/set", { destroy: mine.slice(i, i + c.maxSet) }]]);
      destroyed += (r.destroyed ?? []).length;
      if (Object.keys(r.notDestroyed ?? {}).length) throw new Error("some probe messages could not be destroyed");
    }
    // Messages other than ours may match the subject query; stop when a page holds none of ours.
    if (mine.length < q.ids.length && q.ids.length < c.maxGet) return destroyed;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const cmd = process.argv[2];
  const measured = await Jmap.connect("NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD");
  const sender = await Jmap.connect("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2");
  if (cmd === "clean") {
    console.log(`deleted ${await cleanProbes(sender)} probe messages of the sender and ${await cleanProbes(measured)} of the measured account`);
  } else if (cmd === "send") {
    const to = (await measured.identity()).email;
    const r = await sendProbe(sender, await sender.identity(), to, "check", 1);
    console.log(`submitted in ${r.ended - r.began} ms; run "clean" to remove it`);
  } else {
    console.error("usage: compare-steady-mail.mjs clean|send");
    process.exit(2);
  }
}
