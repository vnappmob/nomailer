import type { Rule, RuleCondition } from "../bridge";

const CONDITION: Record<RuleCondition["kind"], string> = {
  from: "Sender contains",
  to: "To contains",
  cc: "Cc contains",
  subject: "Subject contains",
  attachment: "Has an attachment",
};

function condition(c: RuleCondition): string {
  return c.kind === "attachment" ? CONDITION.attachment : `${CONDITION[c.kind]} "${c.text}"`;
}

/** The line about rules of a POP account (card p6-02, D73; approved screen settings-rules-pop). */
export const LOCAL_LINE = "Rules run on this computer · not synced";
export const LOCAL_HELP =
  "This is a POP account, so rules run here when NoMailer downloads mail, from top to bottom. They are not synced to webmail or to other devices. Mail already in folders is not touched; use Run now in Mail for that.";

/**
 * Rules that run on this computer on new mail for an IMAP account whose server keeps no rules
 * (card p5-14, D82; approved screens settings-rules-local, settings-rules-local-dialog and
 * mail-rule-dialog-local).
 */
export const ARRIVAL_LINE = "Rules run on this computer while NoMailer is open";
export const ARRIVAL_DIALOG_LINE = "Runs on this computer while NoMailer is open";
export const ARRIVAL_HELP =
  "This server does not keep rules, so NoMailer runs them here on new mail in the Inbox, from top to bottom. Moves, flags and the rest are made on the server, so your phone and webmail show the result. Mail that arrives while NoMailer is closed is sorted the next time it opens.";
export const ARRIVAL_CAPTION = "Rules run from top to bottom. Other devices may show new mail in the Inbox for a moment.";
export const ARRIVAL_CAPTION_HELP =
  "The server puts new mail in the Inbox. Your phone or webmail can show it, and notify you, before NoMailer moves it a few seconds later. If another mail app on this mailbox also has rules, such as Mail on a Mac, keep each rule in one app so the two do not act on the same message.";
export const ARRIVAL_CREATE_NOTE =
  "This account's rules run on this computer while NoMailer is open. What they do is made on the server, so your other devices see it.";
export const CHECKING_LINE = "Checking whether this server keeps rules…";

/** Rules kept on this computer after the server began to keep rules (approved screen settings-rules-local-kept). */
export function keptTitle(n: number): string {
  return n === 1 ? "1 rule from this computer is no longer used." : `${n} rules from this computer are no longer used.`;
}
export const KEPT_TEXT =
  "This server now runs rules itself, so NoMailer stopped running the rules it kept for this account. They are listed below. Add the ones you need with Edit rules…";
export function keptConfirm(n: number): string {
  return n === 1
    ? "Delete the rule kept on this computer? This cannot be undone."
    : `Delete the ${n} rules kept on this computer? This cannot be undone.`;
}

/** The count line of Run rules now (approved screen settings-rules-local-run). */
export function runCountLine(matched: number, total: number, folder: string): string {
  return matched === 0
    ? `No messages in ${folder} match the chosen rules.`
    : `${matched} of ${total} messages in ${folder} match the chosen rules.`;
}

/** The status-bar line while Run rules now sends its changes (approved screen settings-rules-local-run). */
export function runningLine(done: number, total: number): string {
  return `Running rules · ${done} of ${total}`;
}

/** The status-bar line after rules sorted mail that arrived while NoMailer was closed (approved screen mail-rules-local-sorted). */
export function sortedLine(moved: number): string {
  return moved === 1 ? "Rules moved 1 new message" : `Rules moved ${moved} new messages`;
}
export function sortedTitle(account: string, folders: readonly { name: string; count: number }[]): string {
  return `${account}: ${folders.map((f) => `${f.name} ${f.count}`).join(", ")}. Click to show the rules.`;
}

/** The warning about webmail filters that keep mail from a POP account, and its [?]. */
export const MISSING_TITLE = "Some mail will not reach NoMailer";
export const MISSING_HELP =
  "Webmail filters on the server move these messages out of the Inbox before NoMailer downloads it. POP only downloads the Inbox, so they stay on the server.";
export const MISSING_FOOT = "Change or remove these filters in webmail. NoMailer only reads them.";

/**
 * One line for the rules list in Settings, worded like the rule editor: "Sender contains "x" · move to Vendors, flag".
 * `folders`, when given, marks a local rule whose folder is not among them. `arrival` (card p5-14) drops
 * "(on this computer)": such rules move mail into the account's folders on the server.
 */
export function ruleSummary(rule: Rule, local = false, folders?: readonly string[], arrival = false): string {
  const when = rule.conditions.length === 0 ? "Every message" : rule.conditions.map(condition).join(", ");
  const actions: string[] = [];
  // Rules of a POP account file into folders on this computer (card p6-02);
  // one whose folder is gone says so (card p6-03).
  const missing = local && folders !== undefined && !folders.includes(rule.folder);
  if (rule.action === "move") actions.push(`move to ${rule.folder}${missing ? " (not found)" : local && !arrival ? " (on this computer)" : ""}`);
  if (rule.action === "delete") actions.push("delete");
  if (rule.markRead) actions.push("mark as read");
  if (rule.flag) actions.push("flag");
  if (rule.stop) actions.push("stop processing more rules");
  return actions.length === 0 ? when : `${when} · ${actions.join(", ")}`;
}
