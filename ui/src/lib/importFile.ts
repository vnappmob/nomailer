// Helpers of the calendar and contacts file import (Settings, "Import from Outlook").
import type { CsvMapping, PimRunResult } from "../bridge/types";

/** Labels of the contact fields a CSV column can fill, in the order the form shows them. */
export const FIELD_LABELS: Record<string, string> = {
  given: "First name",
  middle: "Middle name",
  surname: "Last name",
  jobTitle: "Job title",
  company: "Company",
  email1: "Email 1",
  email2: "Email 2",
  email3: "Email 3",
  mobilePhone: "Phone · Mobile",
  businessPhone: "Phone · Work",
  businessPhone2: "Phone · Work 2",
  homePhone: "Phone · Home",
  homePhone2: "Phone · Home 2",
  otherPhone: "Phone · Other",
  businessStreet: "Work address · Street",
  businessCity: "Work address · City",
  businessState: "Work address · State",
  businessPostalCode: "Work address · Postal code",
  businessCountry: "Work address · Country",
  homeStreet: "Home address · Street",
  homeCity: "Home address · City",
  homeState: "Home address · State",
  homePostalCode: "Home address · Postal code",
  homeCountry: "Home address · Country",
  otherStreet: "Other address · Street",
  otherCity: "Other address · City",
  otherState: "Other address · State",
  otherPostalCode: "Other address · Postal code",
  otherCountry: "Other address · Country",
  birthday: "Birthday",
  notes: "Notes",
};

export function fieldLabel(id: string): string {
  return FIELD_LABELS[id] ?? id;
}

/** The field a column fills, or null. */
export function fieldOfColumn(mapping: CsvMapping[], column: number): string | null {
  return mapping.find((m) => m.column === column)?.field ?? null;
}

/**
 * Sets the field of a column (null for none). A column fills one field and a
 * field takes one column, so the previous owners are cleared.
 */
export function setColumnField(
  mapping: CsvMapping[],
  column: number,
  field: string | null,
): CsvMapping[] {
  return mapping.map((m) => {
    if (field !== null && m.field === field) return { ...m, column };
    if (m.column === column) return { ...m, column: null };
    return m;
  });
}

/** Number of header columns no field takes. */
export function unmatchedColumns(header: string[], mapping: CsvMapping[]): number[] {
  return header.map((_, i) => i).filter((i) => fieldOfColumn(mapping, i) === null);
}

const plural = (n: number, one: string, many: string) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

/** The sentence shown when an import has finished. */
export function resultText(kind: "calendar" | "contacts", r: PimRunResult): string {
  const [one, many] = kind === "calendar" ? ["event", "events"] : ["contact", "contacts"];
  const parts = [`${plural(r.created, one!, many!)} imported`];
  if (r.existing > 0) parts.push(`${r.existing.toLocaleString("en")} already there`);
  const left = r.failed + r.unreadable;
  if (left > 0) parts.push(`${left.toLocaleString("en")} could not be read`);
  if (r.skipped > 0) parts.push(`${r.skipped.toLocaleString("en")} skipped`);
  return parts.join(", ") + ".";
}
