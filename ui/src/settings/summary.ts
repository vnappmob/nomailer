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
  "This is a POP account, so rules run here when nomailer downloads mail, from top to bottom. They are not synced to webmail or to other devices. Mail already in folders is not touched; use Run now in Mail for that.";

/** The warning about webmail filters that keep mail from a POP account, and its [?]. */
export const MISSING_TITLE = "Some mail will not reach nomailer";
export const MISSING_HELP =
  "Webmail filters on the server move these messages out of the Inbox before nomailer downloads it. POP only downloads the Inbox, so they stay on the server.";
export const MISSING_FOOT = "Change or remove these filters in webmail. nomailer only reads them.";

/** One line for the rules list in Settings, worded like the rule editor: "Sender contains "x" · move to Vendors, flag". `folders`, when given, marks a local rule whose folder is not among them. */
export function ruleSummary(rule: Rule, local = false, folders?: readonly string[]): string {
  const when = rule.conditions.length === 0 ? "Every message" : rule.conditions.map(condition).join(", ");
  const actions: string[] = [];
  // Rules of a POP account file into folders on this computer (card p6-02);
  // one whose folder is gone says so (card p6-03).
  const missing = local && folders !== undefined && !folders.includes(rule.folder);
  if (rule.action === "move") actions.push(`move to ${rule.folder}${missing ? " (not found)" : local ? " (on this computer)" : ""}`);
  if (rule.action === "delete") actions.push("delete");
  if (rule.markRead) actions.push("mark as read");
  if (rule.flag) actions.push("flag");
  if (rule.stop) actions.push("stop processing more rules");
  return actions.length === 0 ? when : `${when} · ${actions.join(", ")}`;
}
