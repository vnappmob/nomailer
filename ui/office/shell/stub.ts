/**
 * The shell for the end-to-end tests: `office.html?file=contract-draft-v3.docx` answers from what the
 * reader said of that synthetic file (`ui/e2e/office/<file>.json`, written by `record.mjs`).
 *
 * `&live=<address>` asks a reader behind that address instead, `&fails=<code>` refuses to open the
 * file, `&failsAt=<method>` refuses that one question, `&macros` and `&simplified` say so of the
 * file, `&cut` says it is longer than what is shown, `&slow=<ms>` waits before it opens.
 * `&comments=<n>` gives the document so many comments, `&words=<n>` its fourth paragraph so many
 * more words, `&page=<points>` makes its first page so wide and high.
 * `&head=<rows>` answers a sheet with its first rows and says a moment later that the rest was read,
 * which with `&cut` is more than is shown. `&bare` puts a link on the empty cell B19,
 * `&over=<x>` a drawing on the rows 19 and 20 so many pixels from the left (a slide of the synthetic
 * deck), `&late=<ms>` answers the question for the drawings of a sheet so much later. What the page asked for is in `window.__office`.
 */
import type { OfficeLink, OfficeShell, Opened, SheetRead } from "./types";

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

let sheetRead: (e: SheetRead) => void = () => {};
const heads = new Set<string>();
/** The first rows of a sheet, the first time it is asked for. */
function head(whole: { sheetIndex: number; fileVersion: string }, sheet: string): unknown {
  if (heads.has(sheet)) return params.has("cut") ? fail("too_large") : whole;
  heads.add(sheet);
  setTimeout(() => sheetRead({ sheetIndex: whole.sheetIndex, fileVersion: whole.fileVersion, error: null }), 300);
  const rows = Number(params.get("head"));
  return { ...whole, complete: false, rowsRead: rows, lastRow: rows - 1 };
}

interface Pages {
  pages: { width: number; height: number }[];
  fragments: { paragraph: number; text: string; end: number; textRange: [number, number] }[];
  comments: unknown[];
}
function longer(layout: Pages) {
  const comments = Number(params.get("comments"));
  layout.comments = Array.from({ length: comments }, (_, i) => ({ id: String(i), author: "Dana Reyes", initials: "DR", date: null, text: `Comment ${i}`, parent: null, done: false, start: [3, 0], end: [3, 6], textStart: [3, 0], textEnd: [3, 6] }));
  const words = Number(params.get("words"));
  const fourth = layout.fragments.find((f) => f.paragraph === 3)!;
  if (words) {
    fourth.text += " zebra".repeat(words);
    fourth.end = fourth.textRange[1] = fourth.text.length;
  }
  const page = Number(params.get("page"));
  if (page) Object.assign(layout.pages[0], { width: page, height: page });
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
    if (method === "wordLayout") longer(json as never);
    if (params.has("head") && method === "layout") return head(json as never, String(args?.sheet));
    if (params.has("bare") && method === "links") (json as unknown[]).push({ row: 18, col: 1, lastRow: 18, lastCol: 3, url: "https://harbor.example/other", location: null });
    if (params.has("late") && method === "charts") await new Promise((done) => setTimeout(done, Number(params.get("late"))));
    if (params.has("over") && method === "charts") {
      const deck = (await recorded["../../e2e/office/q4-vendor-review.pptx.json"]()).default;
      const ambd = Object.values(deck).find((a) => a.bytes)?.bytes;
      (json as { charts: unknown[] }).charts.push({ id: 1, name: "Box", kind: "shape", from: { row: 18, col: 0, dx: Number(params.get("over")), dy: 0 }, to: null, width: 71, height: 40, native: true, anchor: 0, list: ambd });
    }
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
    const link: OfficeLink = { href: url, url, host, asciiHost: host, registrable: host, reasons: [], blank: !text.trim() };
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
  onSheetComplete(done) {
    sheetRead = done;
    return Promise.resolve(() => {});
  },
};
