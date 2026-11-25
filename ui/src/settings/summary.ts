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

/** One line for the rules list in Settings, worded like the rule editor: "Sender contains "x" · move to Vendors, flag". */
export function ruleSummary(rule: Rule): string {
  const when = rule.conditions.length === 0 ? "Every message" : rule.conditions.map(condition).join(", ");
  const actions: string[] = [];
  if (rule.action === "move") actions.push(`move to ${rule.folder}`);
  if (rule.action === "delete") actions.push("delete");
  if (rule.markRead) actions.push("mark as read");
  if (rule.flag) actions.push("flag");
  if (rule.stop) actions.push("stop processing more rules");
  return actions.length === 0 ? when : `${when} · ${actions.join(", ")}`;
}
