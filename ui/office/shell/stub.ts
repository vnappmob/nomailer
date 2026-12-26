/**
 * The shell for the end-to-end tests: `office.html?file=contract-draft-v3.docx` answers from what the
 * reader said of that synthetic file (`ui/e2e/office/<file>.json`, written by `record.mjs`).
 *
 * `&live=<address>` asks a reader behind that address instead, `&fails=<code>` refuses to open the
 * file, `&failsAt=<method>` refuses that one question, `&macros` and `&simplified` say so of the
 * file, `&cut` says it is longer than what is shown, `&slow=<ms>` waits before it opens. What the page asked for is in `window.__office`.
 */
import type { MessageLink } from "../../src/bridge/types";
import type { OfficeShell, Opened } from "./types";

interface Answer {
  json?: unknown;
  bytes?: string;
}

const params = new URLSearchParams(location.search);
const file = params.get("file") ?? "";
const live = params.get("live");
const recorded = import.meta.glob<{ default: Record<string, Answer> }>("../../e2e/office/*.json");

/** What was asked, in order: `save`, `open`, `link <address>`, `close`. */
const asked: string[] = [];
const say = { fails: params.get("fails"), failsAt: params.get("failsAt"), message: params.get("message") ?? "", noApp: params.has("noApp") };
// `__nomailerStub`: the page runs without a shell, as the WKWebView checks ask of every page.
Object.assign(window, { __office: { asked, say }, __nomailerStub: {} });

const fail = (code: string) => Promise.reject(JSON.stringify({ kind: "failed", code, message: say.message }));

/** Questions by method and arguments, without the id of a search, which is new each time. */
function key(method: string, args: Record<string, unknown> = {}) {
  const plain = JSON.stringify(args, (k, v: unknown) => (k === "searchId" ? undefined : v));
  return `${method} ${plain}`;
}

async function answer(method: string, args?: Record<string, unknown>): Promise<unknown> {
  if (say.failsAt === method) return fail("corrupt");
  if (method === "findCancel") return null;
  if (live) {
    const r = await fetch(live, { method: "POST", body: JSON.stringify({ file, method, args, key: key(method, args) }) });
    if (!r.ok) throw await r.text();
    return r.headers.get("content-type") === "application/json" ? r.json() : r.arrayBuffer();
  }
  const all = (await recorded[`../../e2e/office/${file}.json`]()).default;
  const found = all[key(method, args)];
  if (!found) {
    console.error(`Not recorded: ${key(method, args)}`);
    return fail("internal");
  }
  if (found.bytes === undefined) {
    const json = structuredClone(found.json);
    if (params.has("cut") && (method === "deckLayout" || method === "wordLayout")) Object.assign(json as object, { truncated: true });
    return json;
  }
  return Uint8Array.from(atob(found.bytes), (c) => c.charCodeAt(0)).buffer;
}

export const shell: OfficeShell = {
  name: () => Promise.resolve(params.get("name") ?? file),
  async open() {
    await new Promise((done) => setTimeout(done, Number(params.get("slow") ?? 0)));
    if (say.fails) return fail(say.fails);
    const opened = (await answer("open")) as Opened;
    return { ...opened, name: params.get("name") ?? file, macros: params.has("macros"), simplified: params.has("simplified") };
  },
  read: answer,
  save(open) {
    asked.push(open ? "open" : "save");
    return open && say.noApp ? Promise.reject("No app on this computer can open this file. Use Save instead.") : Promise.resolve();
  },
  // As the core answers for the two web links of the synthetic workbook.
  link(url, text) {
    if (!/^https?:/.test(url)) return Promise.resolve(null);
    const host = new URL(url).hostname;
    const shownHost = /^www\.[\w.]+$/.exec(text)?.[0].slice(4);
    const link: MessageLink = { href: url, url, host, asciiHost: host, registrable: host, reasons: [] };
    if (shownHost && shownHost !== host) Object.assign(link, { shownHost, reasons: ["mismatch"], href: "https://nomailer-link.invalid/0123456789abcdef" });
    return Promise.resolve(link);
  },
  openLink(url) {
    asked.push(`link ${url}`);
    return Promise.resolve();
  },
  close() {
    asked.push("close");
    return Promise.resolve();
  },
  onSheetComplete: () => Promise.resolve(() => {}),
};
