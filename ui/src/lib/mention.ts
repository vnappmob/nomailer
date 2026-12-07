/**
 * @mention in the composer (card ux-97, D96; screens `cmpx-mention-suggest`
 * and `cmpx-mention-added`): typing @ and letters in the body suggests
 * people from the same source as the To field's autocomplete; choosing one
 * inserts "@Name" as a link to their address and adds them to To.
 */
import type { Suggestion } from "../bridge";

/** At most this many characters after @ are read as a name being typed. */
const MAX_QUERY = 40;

/**
 * The name being typed after an @ that ends `before` (the text of the
 * paragraph up to the cursor), and how many characters the @ and the name
 * take; null when the cursor is not right after "@letters". The @ must start
 * the paragraph or follow a space or an opening bracket, so an address
 * typed in the body ("lan@example.test") never opens the list.
 */
export function mentionQuery(before: string): { query: string; length: number } | null {
  const m = /(?:^|[\s(\[{"'“‘])@([\p{L}\p{N}][\p{L}\p{N}._'’-]*(?: [\p{L}\p{N}][\p{L}\p{N}._'’-]*)?)$/u.exec(before);
  if (!m) return null;
  const query = m[1]!;
  if (query.length > MAX_QUERY) return null;
  return { query, length: query.length + 1 };
}

/** The suggestions a mention offers: people only, no groups or distribution lists. */
export function mentionCandidates(found: readonly Suggestion[]): Suggestion[] {
  const seen = new Set<string>();
  return found.filter((s) => {
    if (s.kind === "group" || s.kind === "list" || s.email === "") return false;
    const key = s.email.toLowerCase();
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/** The text a mention inserts: "@" and the person's name, or their address without one. */
export function mentionText(s: Pick<Suggestion, "name" | "email">): string {
  const name = s.name?.trim();
  return `@${name && name !== "" ? name : s.email}`;
}

/** The notice after a mention added someone to To. */
export function mentionNotice(s: Pick<Suggestion, "name" | "email">): string {
  const name = s.name?.trim();
  return `${name && name !== "" ? name : s.email} was added to To because you mentioned them.`;
}

/** The sections of the list, in order (the To field's own order). */
export const MENTION_SECTIONS: ReadonlyArray<{ kind: Suggestion["kind"]; title: string }> = [
  { kind: "contact", title: "Contacts" },
  { kind: "directory", title: "Directory" },
  { kind: "recent", title: "Recent" },
];

/** The candidates in the order the list shows them, so arrow keys follow the rows. */
export function mentionOrder(list: readonly Suggestion[]): Suggestion[] {
  return MENTION_SECTIONS.flatMap((sec) => list.filter((s) => s.kind === sec.kind));
}
