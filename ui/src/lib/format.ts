import type { Address, Mailbox } from "../bridge";

export function addressLabel(a: Address): string {
  return a.name && a.name.trim() !== "" ? a.name : a.email;
}

export function addressFull(a: Address): string {
  return a.name && a.name.trim() !== "" ? `${a.name} <${a.email}>` : a.email;
}

export function addressList(list: Address[]): string {
  return list.map(addressFull).join(", ");
}

/** Whole calendar days from `d` to `now`, in local time (0 today, 1 yesterday). */
function daysAgo(d: Date, now: Date): number {
  const a = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const b = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  return Math.round((b - a) / 86_400_000);
}

function time(d: Date): string {
  return d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

/**
 * The date in the message list: the time today, the weekday within the last
 * week, otherwise the day and month (and the year when it is not this year),
 * as Outlook and Mail show it. The full date and time are on hover.
 */
export function shortDate(seconds: number | null, now: Date = new Date()): string {
  if (seconds === null) return "";
  const d = new Date(seconds * 1000);
  const days = daysAgo(d, now);
  if (days === 0) return time(d);
  if (days > 0 && days < 7) return d.toLocaleDateString(undefined, { weekday: "short" });
  return d.toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
    year: d.getFullYear() === now.getFullYear() ? undefined : "numeric",
  });
}

/**
 * The date in the reading pane: "Today 07:10", "Yesterday 16:45", the
 * weekday within the last week, otherwise the weekday and date, all with the
 * time and without seconds (ux-01; "Friendly dates" in docs/06).
 */
export function readingDate(seconds: number | null, now: Date = new Date()): string {
  if (seconds === null) return "";
  const d = new Date(seconds * 1000);
  const days = daysAgo(d, now);
  if (days === 0) return `Today ${time(d)}`;
  if (days === 1) return `Yesterday ${time(d)}`;
  const date =
    days > 1 && days < 7
      ? d.toLocaleDateString(undefined, { weekday: "short" })
      : d.toLocaleDateString(undefined, {
          weekday: "short",
          day: "numeric",
          month: "short",
          year: d.getFullYear() === now.getFullYear() ? undefined : "numeric",
        });
  return `${date} ${time(d)}`;
}

/** The full date and time, for a tooltip. */
export function longDate(seconds: number | null): string {
  return seconds === null ? "" : new Date(seconds * 1000).toLocaleString();
}

const ROLE_ORDER = ["inbox", "drafts", "sent", "archive", "junk", "trash"];

export interface MailboxNode {
  mailbox: Mailbox;
  depth: number;
}

/** Mailboxes as a flat tree: roles first in Outlook order, then by name. */
export function mailboxTree(mailboxes: Mailbox[]): MailboxNode[] {
  const rank = (m: Mailbox) => {
    // "On this computer" comes after every server folder (card ux-41).
    if (m.local && m.parentId === null) return ROLE_ORDER.length + 1;
    const i = m.role === null ? -1 : ROLE_ORDER.indexOf(m.role);
    return i === -1 ? ROLE_ORDER.length : i;
  };
  const sorted = [...mailboxes].sort(
    (a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name),
  );
  const ids = new Set(mailboxes.map((m) => m.id));
  const out: MailboxNode[] = [];
  const visit = (parent: number | null, depth: number) => {
    for (const m of sorted) {
      const p = m.parentId !== null && ids.has(m.parentId) ? m.parentId : null;
      if (p === parent) {
        out.push({ mailbox: m, depth });
        if (depth < 10) visit(m.id, depth + 1);
      }
    }
  };
  visit(null, 0);
  return out;
}

/** A byte count for people: "812 B", "1.4 MB". */
export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** Milliseconds since the epoch as the value of a `datetime-local` input, in local time. */
export function toLocalInput(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** The value of a `datetime-local` input (local time) as milliseconds, or null if it is empty or invalid. */
export function fromLocalInput(value: string): number | null {
  if (!value) return null;
  const ms = new Date(value).getTime();
  return Number.isNaN(ms) ? null : ms;
}

/** Up to two letters for a sender circle: the first letters of the first and last word of the name, else of the address. */
export function initials(a: Address): string {
  const words = (a.name ?? "")
    .replace(/[^\p{L}\p{N}\s]/gu, " ")
    .split(/\s+/)
    .filter((w) => w !== "");
  if (words.length > 0) {
    const first = words[0] ?? "";
    const last = words.length > 1 ? (words[words.length - 1] ?? "") : "";
    return (Array.from(first)[0] ?? "").concat(Array.from(last)[0] ?? "").toUpperCase();
  }
  const local = a.email.split("@")[0] ?? "";
  const letters = Array.from(local.replace(/[^\p{L}\p{N}]/gu, ""));
  return letters.slice(0, 2).join("").toUpperCase() || "?";
}

/** Which of the four calendar colours (1 to 4) tints a sender's circle; stable for an address. */
export function senderTint(a: Address): 1 | 2 | 3 | 4 {
  let hash = 0;
  for (const ch of a.email.toLowerCase()) hash = (hash * 31 + (ch.codePointAt(0) ?? 0)) >>> 0;
  return ((hash % 4) + 1) as 1 | 2 | 3 | 4;
}

/** A short label for an attachment's type, from its file name or media type: "PDF", "XLS", "IMG". */
export function fileKind(name: string, contentType: string): { label: string; tint: 1 | 2 | 3 | 4 } {
  const ext = (name.includes(".") ? (name.split(".").pop() ?? "") : "").toLowerCase();
  const type = contentType.toLowerCase();
  if (ext === "pdf" || type === "application/pdf") return { label: "PDF", tint: 4 };
  if (["xls", "xlsx", "csv", "ods", "numbers"].includes(ext)) return { label: "XLS", tint: 1 };
  if (["doc", "docx", "odt", "rtf", "pages", "txt"].includes(ext)) return { label: "DOC", tint: 2 };
  if (["ppt", "pptx", "odp", "key"].includes(ext)) return { label: "PPT", tint: 3 };
  if (type.startsWith("image/")) return { label: "IMG", tint: 3 };
  if (["zip", "7z", "rar", "gz", "tar"].includes(ext)) return { label: "ZIP", tint: 2 };
  if (ext !== "" && ext.length <= 4) return { label: ext.toUpperCase(), tint: 2 };
  return { label: "FILE", tint: 2 };
}

/**
 * When an event hit starts, for a list: the day (the weekday within the next
 * week, otherwise the date) and the time range, or only the day for an
 * all-day event. `start` and `end` are milliseconds since the Unix epoch.
 */
export function eventWhen(hit: { start: number; end: number; allDay: boolean }, now: Date = new Date()): string {
  const start = new Date(hit.start);
  const days = -daysAgo(start, now);
  const day =
    days === 0
      ? "Today"
      : days === 1
        ? "Tomorrow"
        : days > 1 && days < 7
          ? start.toLocaleDateString(undefined, { weekday: "short" })
          : start.toLocaleDateString(undefined, {
              weekday: "short",
              day: "numeric",
              month: "short",
              year: start.getFullYear() === now.getFullYear() ? undefined : "numeric",
            });
  if (hit.allDay) return day;
  return `${day} ${time(start)}–${time(new Date(hit.end))}`;
}
