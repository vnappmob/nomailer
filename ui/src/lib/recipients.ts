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
