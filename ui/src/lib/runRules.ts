/**
 * Run rules now for an account whose rules run on this computer on new mail
 * (card p5-14, D82; approved screen settings-rules-local-run): which rules
 * can be chosen and which are chosen first. Pure functions; the core checks
 * the same again before it runs anything.
 */

import type { RuleRow, Rules } from "../bridge";

/** One rule of the dialog's list. */
export interface RunChoice {
  block: number;
  name: string;
  /** It can be chosen. */
  runnable: boolean;
  /** Chosen when the dialog opens. */
  chosen: boolean;
  /** Shown at the end of the row: why it cannot be chosen, or "Off". */
  note: string | null;
}

/** Why a rule cannot run on stored mail, or null when it can. */
export function cannotRun(row: RuleRow, rules: Pick<Rules, "folders" | "folderRoles">): string | null {
  const rule = row.rule;
  if (!rule) return "Created in webmail";
  if (rule.action === "move" && (rule.folder === "" || !rules.folders.includes(rule.folder))) return "Folder not found";
  // A delete moves to the Trash folder, which the account must have.
  if (rule.action === "delete" && rules.folderRoles && !rules.folderRoles.includes("trash")) return "Folder not found";
  // Cc is not kept with stored messages, so a rule on it can only run on new mail.
  if (rule.conditions.some((c) => c.kind === "cc")) return "Runs on new mail only";
  return null;
}

/** The dialog's list: rules that are on are chosen; rules that are off can be chosen, as in Outlook. */
export function runChoices(rules: Pick<Rules, "rows" | "folders" | "folderRoles">): RunChoice[] {
  return rules.rows.map((row) => {
    const why = cannotRun(row, rules);
    return {
      block: row.block,
      name: row.name,
      runnable: why === null,
      chosen: why === null && row.enabled,
      note: why ?? (row.enabled ? null : "Off"),
    };
  });
}

/** The folder Run in starts at: the Inbox, else the first folder. */
export function startFolder(rules: Pick<Rules, "folders" | "folderRoles">): string {
  const i = rules.folderRoles?.indexOf("inbox") ?? -1;
  return i >= 0 && rules.folders[i] !== undefined ? rules.folders[i] : (rules.folders.find((f) => f.toLowerCase() === "inbox") ?? rules.folders[0] ?? "");
}
