// The person line of a message list row (cards ux-15, ux-18). In Sent and
// Drafts, as in Outlook, a row names the recipients instead of the user, and
// drafts carry a "Draft" label. See "Message list rows: recipients and
// attachments" in docs/02-architecture.md.
import type { Address, EmailRow } from "../bridge";
import { addressLabel } from "./format.ts";

/** What the list shows: a folder (with its role) or search results across folders. */
export interface ListContext {
  role: string | null;
  search: boolean;
}

export interface PersonLine {
  text: string;
  /** The address the initials and tint come from. */
  person: Address | undefined;
  /** Show the "Draft" label. */
  draft: boolean;
}

/** "To: Ann Lee, Bob +2": the first two recipients, then the number of others. */
export function recipientsText(to: Address[]): string {
  if (to.length === 0) return "(no recipients)";
  const names = to.slice(0, 2).map(addressLabel).join(", ");
  return to.length > 2 ? `To: ${names} +${to.length - 2}` : `To: ${names}`;
}

/** The person line of `row` in the list `context`. */
export function personLine(row: EmailRow, context: ListContext): PersonLine {
  const outgoing = context.search
    ? row.inSentOrDrafts === true
    : context.role === "sent" || context.role === "drafts";
  const draft = row.draft === true || (!context.search && context.role === "drafts");
  if (outgoing) {
    const to = row.to ?? [];
    return { text: recipientsText(to), person: to[0], draft };
  }
  const sender = row.from[0];
  return { text: sender ? addressLabel(sender) : "(unknown sender)", person: sender, draft };
}
