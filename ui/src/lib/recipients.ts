import type { Address } from "../bridge";

/** One entry of a recipient field. `valid` is false for text that is not yet an address. */
export interface Recipient {
  name: string | null;
  /** The address, or the raw text when it is not valid. */
  email: string;
  valid: boolean;
}

/** The same loose check as the core's `valid_email`: one `@`, text on both sides, no spaces or delimiters. */
export function validEmail(email: string): boolean {
  const at = email.indexOf("@");
  if (at <= 0 || at === email.length - 1 || email.indexOf("@", at + 1) !== -1) return false;
  return !/[\s<>,;"()[\]\\\u0000-\u001f]/.test(email);
}

function entryOf(text: string): Recipient {
  const open = text.lastIndexOf("<");
  if (open !== -1 && text.endsWith(">")) {
    const email = text.slice(open + 1, -1).trim();
    const name = text.slice(0, open).trim().replace(/^"+|"+$/g, "").trim();
    return { name: name === "" ? null : name, email, valid: validEmail(email) };
  }
  return { name: null, email: text, valid: validEmail(text) };
}

/** Splits a recipient field the way the core parses it: commas or semicolons outside quotes and angle brackets. */
export function parseRecipients(field: string): Recipient[] {
  const out: Recipient[] = [];
  let entry = "";
  let quoted = false;
  let angle = false;
  for (const c of field + ",") {
    if (c === '"') {
      quoted = !quoted;
      entry += c;
    } else if (c === "<" && !quoted) {
      angle = true;
      entry += c;
    } else if (c === ">" && !quoted) {
      angle = false;
      entry += c;
    } else if ((c === "," || c === ";") && !quoted && !angle) {
      const t = entry.trim();
      if (t !== "") out.push(entryOf(t));
      entry = "";
    } else {
      entry += c;
    }
  }
  return out;
}

/** One entry as text for the draft: `Name <address>`, the name quoted when it holds a delimiter. */
export function formatRecipient(r: Recipient): string {
  const name = r.name?.replace(/"/g, "").trim() ?? "";
  if (name === "" || !r.valid) return r.email;
  return /[,;<>]/.test(name) ? `"${name}" <${r.email}>` : `${name} <${r.email}>`;
}

export function formatRecipients(list: Recipient[]): string {
  return list.map(formatRecipient).join(", ");
}

/** A mail address as a recipient. */
export function fromAddress(a: Address): Recipient {
  return { name: a.name, email: a.email, valid: validEmail(a.email) };
}

/** `list` with `add` appended, skipping addresses already there (case-insensitive). */
export function addRecipients(list: Recipient[], add: Recipient[]): Recipient[] {
  const out = [...list];
  for (const r of add) {
    if (!out.some((o) => o.email.toLowerCase() === r.email.toLowerCase())) out.push(r);
  }
  return out;
}

/** The three recipient boxes of a message. */
export type Box = "to" | "cc" | "bcc";
export const BOXES: readonly Box[] = ["to", "cc", "bcc"];

/** The domain of an address, lower case; null when there is none. */
export function domainOf(email: string): string | null {
  const at = email.lastIndexOf("@");
  return at > 0 && at < email.length - 1 ? email.slice(at + 1).trim().toLowerCase() : null;
}

/**
 * The recipients whose address is not at one of `ownDomains` (card ux-95,
 * D89): the domain must match exactly, sub-domains differ. Text that is not
 * an address is not external.
 */
export function externalRecipients(list: Recipient[], ownDomains: readonly string[]): Recipient[] {
  const own = new Set(ownDomains.map((d) => d.toLowerCase()));
  return list.filter((r) => {
    if (!r.valid) return false;
    const d = domainOf(r.email);
    return d !== null && !own.has(d);
  });
}

/** `Name <address>` for the clipboard and for editing a chip as text. */
export function recipientText(r: Recipient): string {
  const name = r.name?.replace(/"/g, "").trim() ?? "";
  if (name === "" || !r.valid) return r.email;
  return `${name} <${r.email}>`;
}

/** Text typed that is not an address and has no `@`: a name waiting for Check names. */
export function isUnresolved(r: Recipient): boolean {
  return !r.valid && !r.email.includes("@");
}

/** `list` without the entry at `index`. */
export function withoutIndex(list: Recipient[], index: number): Recipient[] {
  return list.filter((_, i) => i !== index);
}

/**
 * `list` with `moved` inserted at `at` (clamped), skipping an address already
 * present in the list (case-insensitive).
 */
export function insertRecipient(list: Recipient[], moved: Recipient, at: number): Recipient[] {
  const dupe = list.some((o) => o.email.toLowerCase() === moved.email.toLowerCase());
  if (dupe) return list;
  const out = [...list];
  out.splice(Math.max(0, Math.min(at, out.length)), 0, moved);
  return out;
}

/** The three boxes' entries, as the fields keep them. */
export type Boxes = Record<Box, Recipient[]>;

/**
 * Moves or copies the chip `index` of box `from` into box `to` at position
 * `at`. Within a box it reorders (`at` is a position in the list as it was
 * before the chip left). Moving an address that is already in the target
 * only removes it from the source.
 */
export function moveRecipient(boxes: Boxes, from: Box, index: number, to: Box, at: number, copy: boolean): Boxes {
  const moved = boxes[from][index];
  if (!moved) return boxes;
  const next: Boxes = { to: [...boxes.to], cc: [...boxes.cc], bcc: [...boxes.bcc] };
  if (from === to) {
    if (copy) return boxes;
    const rest = withoutIndex(next[from], index);
    const pos = at > index ? at - 1 : at;
    rest.splice(Math.max(0, Math.min(pos, rest.length)), 0, moved);
    next[from] = rest;
    return next;
  }
  next[to] = insertRecipient(next[to], moved, at);
  if (!copy) next[from] = withoutIndex(next[from], index);
  return next;
}

/** The names of the first three recipients, then "+n more". */
export function nameList(list: Recipient[]): string {
  const names = list.map((r) => r.name ?? r.email);
  return names.length <= 3 ? names.join(", ") : `${names.slice(0, 3).join(", ")} +${names.length - 3} more`;
}
