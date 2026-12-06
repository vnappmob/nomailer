import type { CoreBridge, Suggestion } from "../bridge";
import { BOXES, fromAddress, isUnresolved, validEmail, type Box, type Boxes, type Recipient } from "./recipients.ts";

/** One name that matches more than one person (card ux-95, `cmp-rcpt-check-names`). */
export interface NameQuestion {
  box: Box;
  /** The text as typed. */
  text: string;
  options: Suggestion[];
}

export interface NameCheck {
  /** The boxes with every name that had exactly one match replaced. */
  boxes: Boxes;
  /** Names with several matches, in the order of To, Cc, Bcc. */
  questions: NameQuestion[];
  /** Names nothing matches. */
  unresolved: string[];
}

/** The recipients a suggestion stands for: one address, or a group's members. */
export function suggestionRecipients(s: Suggestion): Recipient[] {
  return s.kind === "group"
    ? s.members.map(fromAddress)
    : [{ name: s.name, email: s.email, valid: validEmail(s.email) }];
}

/** `boxes` with the first name `text` of `box` replaced by what `chosen` stands for; addresses already in the box are not repeated. */
export function applyChoice(boxes: Boxes, box: Box, text: string, chosen: Suggestion): Boxes {
  const list = boxes[box];
  const at = list.findIndex((r) => isUnresolved(r) && r.email === text);
  if (at === -1) return boxes;
  const have = new Set(list.filter((_, i) => i !== at).map((r) => r.email.toLowerCase()));
  const add = suggestionRecipients(chosen).filter((r) => !have.has(r.email.toLowerCase()));
  const next = [...list.slice(0, at), ...add, ...list.slice(at + 1)];
  return { ...boxes, [box]: next };
}

/** True when some recipient is a name that was never turned into an address. */
export function hasUnresolved(boxes: Boxes): boolean {
  return BOXES.some((b) => boxes[b].some(isUnresolved));
}

/**
 * Looks up every name in the boxes (card ux-95, D89): one match replaces the
 * name, several become questions, none stay unresolved. Reads the local store
 * only, through the autocomplete's query.
 */
export async function checkNames(bridge: CoreBridge, accountId: number, boxes: Boxes): Promise<NameCheck> {
  let next = boxes;
  const questions: NameQuestion[] = [];
  const unresolved: string[] = [];
  for (const box of BOXES) {
    for (const r of boxes[box].filter(isUnresolved)) {
      let found: Suggestion[] = [];
      try {
        found = await bridge.suggestRecipients(accountId, r.email);
      } catch {
        found = [];
      }
      const only = found[0];
      if (found.length === 1 && only) next = applyChoice(next, box, r.email, only);
      else if (found.length > 1) questions.push({ box, text: r.email, options: found });
      else unresolved.push(r.email);
    }
  }
  return { boxes: next, questions, unresolved };
}
