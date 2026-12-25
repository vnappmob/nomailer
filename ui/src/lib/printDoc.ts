// Print documents (card p4-20; "Printing" in docs/02-architecture.md and
// "Files in and out" in docs/06-design-system.md).
//
// The reading pane's frame is never printed and never given scripts. Printing
// builds a second document from data: a memo-style header block (every value
// escaped) around the body the core already sanitized, shown in a print-only
// sandboxed frame. Nothing here runs script or fetches anything.

import type { Address } from "../bridge";
import { addressFull } from "./format.ts";

const ENTITIES: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

/** Text for an HTML text node or a quoted attribute. */
export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ENTITIES[c] ?? c);
}

/** The policy of a print document we build ourselves: no scripts, no fetches, pictures only inline. */
export const PRINT_CSP = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; form-action 'none'";

/**
 * The style of the memo header and the calendar pages: black on white, whatever
 * the theme. A link the core put around an address in the text (card ux-140) is
 * for the screen only and prints as the text it was.
 */
export const PRINT_STYLE = `
.nm-memo{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;color:#000;background:#fff;margin:0 0 16px;padding:0 0 12px;border-bottom:1px solid #999}
.nm-memo h1{font-size:20px;font-weight:600;margin:0 0 10px;overflow-wrap:break-word}
.nm-memo table{border-collapse:collapse;font-size:13px}
.nm-memo th{font-weight:400;color:#444;text-align:right;vertical-align:top;padding:1px 10px 1px 0;width:72px;white-space:nowrap}
.nm-memo td{padding:1px 0;overflow-wrap:anywhere}
.nm-cal{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;color:#000;background:#fff;font-size:12px}
.nm-cal h1{font-size:20px;font-weight:600;margin:0 0 12px}
.nm-cal table{border-collapse:collapse;width:100%;table-layout:fixed}
.nm-cal th,.nm-cal td{border:1px solid #bbb;vertical-align:top;padding:4px 6px}
.nm-cal th{font-weight:600;background:#f2f2f2;text-align:left}
.nm-cal td.out{color:#888;background:#fafafa}
.nm-cal .day{font-weight:600;margin:0 0 3px}
.nm-cal ul{list-style:none;margin:0;padding:0}
.nm-cal li{margin:0 0 3px;padding:0 0 0 5px;border-left:3px solid var(--c,#777);overflow-wrap:anywhere;break-inside:avoid}
.nm-cal .time{color:#444}
.nm-cal .where{color:#444}
.nm-cal h2{font-size:14px;font-weight:600;margin:14px 0 4px;break-after:avoid}
.nm-cal tr{break-inside:avoid}
pre.nm-text{white-space:pre-wrap;font:13px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;color:#000;overflow-wrap:anywhere}
a[data-nomailer-address]{color:inherit!important;text-decoration:none!important}
@page{margin:16mm}
`;

export interface MessagePrint {
  subject: string | null;
  from: Address[];
  to: Address[];
  cc: Address[];
  /** The date as the reader shows it. */
  date: string;
  /** File names of the attachments the reader lists. */
  attachments: string[];
  /** The sanitized document the core made for the frame, if the message has HTML. */
  html: string | null;
  text: string | null;
}

/** The memo block: subject, then From, To, Cc, Date and Attachments. */
export function memoHeader(m: MessagePrint): string {
  const rows: [string, string][] = [];
  if (m.from.length > 0) rows.push(["From", m.from.map(addressFull).join(", ")]);
  if (m.to.length > 0) rows.push(["To", m.to.map(addressFull).join(", ")]);
  if (m.cc.length > 0) rows.push(["Cc", m.cc.map(addressFull).join(", ")]);
  if (m.date) rows.push(["Date", m.date]);
  if (m.attachments.length > 0) rows.push(["Attachments", m.attachments.join(", ")]);
  const body = rows.map(([k, v]) => `<tr><th scope="row">${escapeHtml(k)}</th><td>${escapeHtml(v)}</td></tr>`).join("");
  return `<header class="nm-memo"><h1>${escapeHtml(m.subject?.trim() || "(no subject)")}</h1><table>${body}</table></header>`;
}

/**
 * The document to print for a message: the memo header, then the body. When
 * the message has HTML, the core's own document is kept (its policy and its
 * scoped styles) and the header and the print style are put into it; a text
 * message becomes an escaped `<pre>`.
 */
export function messagePrintDocument(m: MessagePrint): string {
  const header = memoHeader(m);
  const html = m.html;
  if (html) {
    const body = html.indexOf("<body>");
    const head = html.indexOf("</head>");
    if (body >= 0 && head >= 0 && head < body) {
      return (
        html.slice(0, head) + `<style>${PRINT_STYLE}</style>` + html.slice(head, body + 6) + header + html.slice(body + 6)
      );
    }
  }
  const text = `<pre class="nm-text">${escapeHtml(m.text ?? "")}</pre>`;
  return shell(`${header}${text}`);
}

function shell(body: string): string {
  return (
    `<!doctype html><html><head><meta charset="utf-8">` +
    `<meta http-equiv="Content-Security-Policy" content="${PRINT_CSP}">` +
    `<style>${PRINT_STYLE}</style></head><body style="margin:0">${body}</body></html>`
  );
}

// ---- calendars ------------------------------------------------------------------

export interface PrintItem {
  /** "09:00 – 10:30", "All day". */
  time: string;
  title: string;
  location: string | null;
  /** A CSS colour for the left border; anything that is not a plain colour is ignored. */
  colour: string | null;
}

export interface PrintDay {
  /** "Mon 23 Nov". */
  label: string;
  /** In the month shown (month view greys the days around it). */
  inRange: boolean;
  items: PrintItem[];
}

export interface CalendarPrint {
  title: string;
  kind: "day" | "week" | "month";
  /** Column headings of the week and month grids ("Mon", …). */
  weekdays: string[];
  /** The days of the view, in order; a whole number of weeks for the grids. */
  days: PrintDay[];
}

/** A colour the print style may use; nothing that could carry other CSS. */
export function safeColour(c: string | null): string | null {
  return c !== null && /^#[0-9a-f]{3,8}$/i.test(c.trim()) ? c.trim() : null;
}

function itemHtml(i: PrintItem): string {
  const colour = safeColour(i.colour);
  const style = colour ? ` style="--c:${colour}"` : "";
  const where = i.location ? ` <span class="where">${escapeHtml(i.location)}</span>` : "";
  return `<li${style}><span class="time">${escapeHtml(i.time)}</span> ${escapeHtml(i.title)}${where}</li>`;
}

function listHtml(items: PrintItem[]): string {
  return items.length === 0 ? "" : `<ul>${items.map(itemHtml).join("")}</ul>`;
}

/** The calendar as a document: a grid for the week and month, a list for a day. */
export function calendarPrintDocument(c: CalendarPrint): string {
  const title = `<h1>${escapeHtml(c.title)}</h1>`;
  let body: string;
  if (c.kind === "day") {
    const day = c.days[0];
    body = day && day.items.length > 0 ? listHtml(day.items) : `<p>Nothing is scheduled.</p>`;
  } else {
    const columns = c.weekdays.length || 7;
    const rows: string[] = [];
    for (let i = 0; i < c.days.length; i += columns) {
      const cells = c.days
        .slice(i, i + columns)
        .map(
          (d) =>
            `<td${d.inRange ? "" : ' class="out"'}><p class="day">${escapeHtml(d.label)}</p>${listHtml(d.items)}</td>`,
        )
        .join("");
      rows.push(`<tr>${cells}</tr>`);
    }
    const head = c.weekdays.map((w) => `<th>${escapeHtml(w)}</th>`).join("");
    body = `<table><thead><tr>${head}</tr></thead><tbody>${rows.join("")}</tbody></table>`;
  }
  return shell(`<main class="nm-cal">${title}${body}</main>`);
}

/** The agenda: the days that have items, one heading each. */
export function agendaPrintDocument(title: string, days: PrintDay[]): string {
  const withItems = days.filter((d) => d.items.length > 0);
  const body =
    withItems.length === 0
      ? `<p>Nothing is scheduled.</p>`
      : withItems.map((d) => `<h2>${escapeHtml(d.label)}</h2>${listHtml(d.items)}`).join("");
  return shell(`<main class="nm-cal"><h1>${escapeHtml(title)}</h1>${body}</main>`);
}
