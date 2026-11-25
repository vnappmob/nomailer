import type { Address, Mailbox, Rule, RuleCondition } from "../bridge";

/**
 * The "Create rule" dialog's model (card p2-23): a rule suggested by a
 * message, as the dialog edits it before it becomes a `Rule`.
 */
export interface RuleForm {
  name: string;
  from: { on: boolean; text: string };
  to: { on: boolean; text: string };
  subject: { on: boolean; text: string };
  attachment: boolean;
  move: { on: boolean; folder: string };
  markRead: boolean;
  flag: boolean;
  stop: boolean;
}

/** The slash-separated path of a folder, as rules name folders. */
export function folderPath(mailboxes: Mailbox[], id: number): string | null {
  const names: string[] = [];
  let at: Mailbox | undefined = mailboxes.find((m) => m.id === id);
  if (!at) return null;
  // The bound guards against a cycle in what a server sent.
  while (at && names.length < 32) {
    names.unshift(at.name);
    const parent: number | null = at.parentId;
    at = parent === null ? undefined : mailboxes.find((m) => m.id === parent);
  }
  return names.join("/");
}

/**
 * Sender and subject are on, as in Outlook's Create Rule; the first
 * recipient is filled in but off. `here` is the folder the message is in, so
 * the default move target is another one.
 */
export function suggestRule(
  message: { from: Address[]; to: Address[]; subject: string | null },
  folders: string[],
  here: string | null,
): RuleForm {
  const sender = message.from[0];
  const subject = (message.subject ?? "").trim();
  const target = folders.find((f) => f !== here) ?? folders[0] ?? "";
  const name = (sender?.name?.trim() || sender?.email || subject || "New rule").slice(0, 60);
  return {
    name,
    from: { on: sender !== undefined, text: sender?.email ?? "" },
    to: { on: false, text: message.to[0]?.email ?? "" },
    subject: { on: subject !== "", text: subject },
    attachment: false,
    move: { on: folders.length > 0, folder: target },
    markRead: false,
    flag: false,
    stop: false,
  };
}

/** The rule the form stands for. Conditions that are off are left out. */
export function ruleFromForm(form: RuleForm): Rule {
  const conditions: RuleCondition[] = [];
  if (form.from.on) conditions.push({ kind: "from", text: form.from.text.trim() });
  if (form.to.on) conditions.push({ kind: "to", text: form.to.text.trim() });
  if (form.subject.on) conditions.push({ kind: "subject", text: form.subject.text.trim() });
  if (form.attachment) conditions.push({ kind: "attachment", text: "" });
  return {
    name: form.name.trim(),
    enabled: true,
    conditions,
    markRead: form.markRead,
    flag: form.flag,
    action: form.move.on ? "move" : "keep",
    folder: form.move.on ? form.move.folder : "",
    stop: form.stop,
  };
}

/** What to fix before the rule can be saved, or null. */
export function formProblem(form: RuleForm): string | null {
  if (form.name.trim() === "") return "Give the rule a name.";
  const rule = ruleFromForm(form);
  if (rule.conditions.length === 0) return "Choose at least one condition, or the rule would apply to every message.";
  if (rule.conditions.some((c) => c.kind !== "attachment" && c.text === "")) {
    return "Fill in every condition you turned on, or turn it off.";
  }
  if (form.move.on && form.move.folder === "") return "Choose the folder to move messages to.";
  if (!form.markRead && !form.flag && !form.move.on && !form.stop) return "Choose at least one action.";
  return null;
}

/** "(1 matches)" would read badly, so the count is worded by hand. */
export function matchWording(count: number): string {
  return count === 1 ? "1 matches" : `${count} match`;
}
