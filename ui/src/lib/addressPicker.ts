/**
 * Helpers of the "Select recipients" dialog (card ux-25, D70): the rows it
 * lists, the search, the selection and the recipients a row stands for.
 */
import type { Address, ContactRow, CoreBridge, DirectoryEntry } from "../bridge";
import { addRecipients, fromAddress, validEmail, type Recipient } from "./recipients.ts";

export type PickerBox = "to" | "cc" | "bcc";

/** One line of the dialog's list. */
export interface PickerRow {
  /** Unique within the list: `c12`, `g40`, `d:<principal id>`. */
  key: string;
  kind: "contact" | "group" | "person" | "list";
  name: string;
  /** Second line: title and organisation, the address, or a member count. */
  detail: string;
  /** A contact or group id (local), for `getContact`. */
  id?: number;
  /** A directory entry's address. */
  email?: string;
}

/** Contacts of a book (not groups) as rows. */
export function contactRows(rows: ContactRow[]): PickerRow[] {
  return rows.map((r) => ({ key: `c${r.id}`, kind: "contact", name: r.name, detail: r.subtitle, id: r.id }));
}

/** A book's groups as rows, before its contacts. */
export function groupRows(groups: { id: number; name: string; members: number }[]): PickerRow[] {
  return groups.map((g) => ({
    key: `g${g.id}`,
    kind: "group",
    name: g.name,
    detail: `Contact group · ${g.members} ${g.members === 1 ? "member" : "members"}`,
    id: g.id,
  }));
}

/** Directory people and distribution lists that have an address; rooms and resources are for events. */
export function directoryRows(entries: DirectoryEntry[]): PickerRow[] {
  return entries
    .filter((e) => (e.kind === "individual" || e.kind === "group") && e.email)
    .map((e) => ({
      key: `d:${e.id}`,
      kind: e.kind === "group" ? "list" : "person",
      name: e.name,
      detail: [e.email, e.kind === "group" ? "Distribution list" : e.description].filter(Boolean).join(" · "),
      email: e.email ?? "",
    }));
}

/** Rows that match every word of `query` in name or detail (which holds the address for the directory). */
export function filterRows(rows: PickerRow[], query: string): PickerRow[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return rows;
  return rows.filter((r) => words.every((w) => `${r.name} ${r.detail}`.toLowerCase().includes(w)));
}

/** The keys between two rows of the shown order, both included, in either direction. */
export function rangeKeys(order: string[], from: string, to: string): string[] {
  const a = order.indexOf(from);
  const b = order.indexOf(to);
  if (a < 0 || b < 0) return [to];
  return order.slice(Math.min(a, b), Math.max(a, b) + 1);
}

/** What a row adds, and how many group members had no address. */
export interface Resolved {
  recipients: Recipient[];
  skipped: number;
}

function firstEmail(emails: { value: string }[]): string | null {
  return emails.map((e) => e.value.trim()).find((v) => validEmail(v)) ?? null;
}

/** The recipients a row stands for; reads cards from the store, never the network. */
export async function resolveRow(bridge: CoreBridge, row: PickerRow): Promise<Resolved> {
  if (row.email !== undefined) {
    const a: Address = { name: row.name, email: row.email };
    return { recipients: [fromAddress(a)], skipped: 0 };
  }
  if (row.id === undefined) return { recipients: [], skipped: 1 };
  const card = await bridge.getContact(row.id);
  if (row.kind === "contact") {
    const email = firstEmail(card.emails);
    return email
      ? { recipients: [fromAddress({ name: card.displayName || null, email })], skipped: 0 }
      : { recipients: [], skipped: 1 };
  }
  const out: Recipient[] = [];
  let skipped = 0;
  for (const m of card.members) {
    const member = await bridge.getContact(m.id);
    const email = firstEmail(member.emails);
    if (email) out.push(fromAddress({ name: member.displayName || null, email }));
    else skipped += 1;
  }
  return { recipients: out, skipped };
}

/** Adds `add` to a box, skipping addresses already there. */
export function addToBox(box: Recipient[], add: Recipient[]): Recipient[] {
  return addRecipients(box, add);
}
