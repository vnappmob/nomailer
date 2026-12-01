/**
 * Words of View rule, the read-only form of a rule created in webmail
 * (card ux-68, approved screen settings-rule-view-webmail).
 */

/** The strip at the top: "Read only." with the reason, and what the list can still do. */
export function roStrip(
  reason: string | null,
  canToggle: boolean,
): { title: string; text: string } {
  const why = reason?.trim() ?? "";
  return {
    title: why ? `Read only. ${why}` : "Read only.",
    text: `You can move${canToggle ? ", turn off" : ""} or delete this rule in the list. To change it, use webmail.`,
  };
}

/** The name of a copy made by "Duplicate as new rule". */
export function copyName(name: string): string {
  return `${name} (copy)`;
}

/** The line above a copy: what it leaves out, which stays in the original rule. */
export function notCopiedText(parts: string[]): string | null {
  if (parts.length === 0) return null;
  const list =
    parts.length === 1
      ? parts[0]
      : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
  return `Not copied: ${list}. ${parts.length === 1 ? "It stays" : "They stay"} in the original rule.`;
}
