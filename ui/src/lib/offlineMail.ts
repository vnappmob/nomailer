/**
 * Offline mail as Settings, the status bar and the search results state it
 * (card ux-36, D49). The wording is in "Mail sync coverage" in
 * docs/06-design-system.md; the behaviour in "Mail sync coverage" in
 * docs/02-architecture.md.
 */
import type { DownloadSpeed, OfflineMail } from "../bridge/types";
import { fileSize } from "./format.ts";

const MIB = 1024 * 1024;

/** The choices of "Download message contents", as months (0 is All). */
export const WINDOWS: readonly { months: number; label: string }[] = [
  { months: 1, label: "Last month" },
  { months: 3, label: "Last 3 months" },
  { months: 6, label: "Last 6 months" },
  { months: 12, label: "Last 12 months" },
  { months: 0, label: "All" },
];

/** The choices of "Storage limit", in MiB (null is No limit). */
export const LIMITS: readonly { mb: number | null; label: string }[] = [
  { mb: 500, label: "500 MB" },
  { mb: 1024, label: "1 GB" },
  { mb: 2048, label: "2 GB" },
  { mb: 5120, label: "5 GB" },
  { mb: 10240, label: "10 GB" },
  { mb: null, label: "No limit" },
];

/**
 * The choices of "Download speed" (card perf-07, D109), as the Design
 * Reference words them (settings-offline-speed).
 */
export const SPEEDS: readonly { speed: DownloadSpeed; label: string; description: string }[] = [
  {
    speed: "fast",
    label: "Fast",
    description: "Downloads without pausing. Some servers may slow down or briefly block the account.",
  },
  { speed: "standard", label: "Standard (recommended)", description: "Pauses briefly between downloads. Suits most servers." },
  {
    speed: "slow",
    label: "Slow",
    description: "One download at a time. For servers with strict limits, or shared by many people.",
  },
];

/** The note under the speeds. */
export const SPEED_NOTE =
  "Recent mail in the Inbox is always downloaded first, as fast as possible, whatever you choose here.";

/** What the folded Advanced row adds: "Download speed: Fast" or "Download speed: Slow"; null for Standard. */
export function speedSummary(speed: DownloadSpeed): string | null {
  if (speed === "standard") return null;
  return `Download speed: ${speed === "fast" ? "Fast" : "Slow"}`;
}

const count = (n: number) => n.toLocaleString("en-US");

/** The limit as the select and the usage line name it. */
export function limitLabel(mb: number | null): string {
  const known = LIMITS.find((l) => l.mb === mb);
  return known ? known.label : fileSize((mb ?? 0) * MIB);
}

/** "640 MB of 2 GB used", or "640 MB used" without a limit. */
export function usageText(o: Pick<OfflineMail, "bodyBytes" | "cacheMb">): string {
  return o.cacheMb === null
    ? `${fileSize(o.bodyBytes)} used`
    : `${fileSize(o.bodyBytes)} of ${limitLabel(o.cacheMb)} used`;
}

/** How full the bar is, 0 to 100; null without a limit, when the bar is hidden. */
export function usagePercent(o: Pick<OfflineMail, "bodyBytes" | "cacheMb">): number | null {
  if (o.cacheMb === null) return null;
  return Math.min(100, Math.floor((o.bodyBytes / (o.cacheMb * MIB)) * 100));
}

/** The line about the search index, which the limit does not count. */
export function searchIndexText(o: Pick<OfflineMail, "searchBytes">): string {
  return `Search index: ${fileSize(o.searchBytes)} (kept for messages removed to save space)`;
}

/** A date as the notice and the search hint give it: "3 August 2026". */
export function dayText(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });
}

/** The notice shown when the storage limit cuts the window short, or null. */
export function limitNotice(o: Pick<OfflineMail, "cutAt">): string | null {
  return o.cutAt === null
    ? null
    : `Storage limit reached. Messages before ${dayText(o.cutAt)} are downloaded when you open them.`;
}

/** The status line of the Offline mail group. */
export function statusLine(o: Pick<OfflineMail, "state" | "stored" | "total" | "slow">): string {
  switch (o.state) {
    case "complete":
      return "Message list: complete.";
    case "waiting":
      return "Message list: waiting for the first update.";
    case "waiting-network":
      return "Message list: waiting for the network.";
    case "slow-down":
      return "The server asked the app to slow down. Downloading continues later.";
    case "low-power":
      return "Paused while Low Power Mode is on.";
    case "metered":
      return "Paused on a metered network.";
    case "downloading":
      return `Message list: ${count(Math.min(o.stored, o.total))} of ${count(o.total)} messages. Downloading in the background${o.slow ? " (slower on battery)" : ""}.`;
  }
}

/** How much of the message list is in the store, 0 to 100 (100 when the server counts nothing). */
export function listPercent(o: Pick<OfflineMail, "stored" | "total">): number {
  return o.total <= 0 ? 100 : Math.min(100, Math.floor((o.stored / o.total) * 100));
}

/**
 * The status bar's "Updating message list · 64%": every account that
 * downloads in the background together, or null when each is complete.
 */
export function updatingText(accounts: readonly (OfflineMail | null)[]): string | null {
  const open = accounts.filter((a): a is OfflineMail => a !== null && a.kind === "offline");
  if (open.every((a) => a.complete)) return null;
  const stored = open.reduce((n, a) => n + Math.min(a.stored, a.total), 0);
  const total = open.reduce((n, a) => n + a.total, 0);
  return `Updating message list · ${listPercent({ stored, total })}%`;
}

/** The period message contents are searched here, for the hint's parenthesis. */
function contents(o: OfflineMail): string {
  if (o.windowMonths === 0) return "all messages";
  const months =
    o.windowMonths === 1 ? "the last month" : o.windowMonths === 12 ? "the last year" : `the last ${o.windowMonths} months`;
  return o.cutAt !== null ? `at least messages received since ${dayText(o.cutAt)}` : `at least ${months}`;
}

/**
 * The one line under the search results (design system, "Search coverage
 * hint"), chosen from what the account can do. Null for an account that
 * keeps its mail on this computer in full, and while the account's offline
 * mail is not known (the first search reads it).
 */
export function searchHint(o: OfflineMail | null, offline: boolean, web: boolean): string | null {
  if (web) return "Searched on the server.";
  if (!o || o.kind === "downloads") return null;
  const period = contents(o);
  let line: string;
  if (o.serverSearch) {
    line = offline
      ? "Searched all mail. Connect to search the contents of older messages."
      : `Searched all mail. Contents of messages downloaded to this computer (${period}) are searched here; the server searches the rest.`;
  } else {
    line = `Searched the subject and people of all mail, and the contents of messages downloaded to this computer (${period}).`;
  }
  return o.complete
    ? line
    : `The message list is still downloading (${listPercent(o)}%), so some older messages may be missing. ${line}`;
}

/** The reading pane's notice for a body that is not on this computer while offline. */
export const NOT_DOWNLOADED = "This message isn't downloaded. It will be when you're back online.";
