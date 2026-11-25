/**
 * Helpers for the organization's directory in Contacts (card p4-21).
 */
import type { DirectoryEntry } from "../bridge";

/** People and distribution lists that match every word of `query`, by name. */
export function directoryPeople(entries: DirectoryEntry[], query: string): DirectoryEntry[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return entries.filter(
    (e) =>
      (e.kind === "individual" || e.kind === "group") &&
      words.every((w) => `${e.name} ${e.email ?? ""} ${e.description ?? ""}`.toLowerCase().includes(w)),
  );
}

/** The type in words. */
export function kindLabel(kind: DirectoryEntry["kind"]): string {
  switch (kind) {
    case "group":
      return "Distribution list";
    case "location":
      return "Room";
    case "resource":
      return "Resource";
    case "individual":
      return "Person";
    default:
      return "Other";
  }
}

/** "Updated just now", "Updated 5 minutes ago", "Updated 3 hours ago", or a date. */
export function updatedText(at: number, now: number): string {
  const minutes = Math.max(0, Math.round((now - at) / 60_000));
  if (minutes < 1) return "Updated just now.";
  if (minutes < 60) return `Updated ${minutes} ${minutes === 1 ? "minute" : "minutes"} ago.`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `Updated ${hours} ${hours === 1 ? "hour" : "hours"} ago.`;
  return `Updated ${new Date(at).toLocaleDateString(undefined, { day: "numeric", month: "short" })}.`;
}
