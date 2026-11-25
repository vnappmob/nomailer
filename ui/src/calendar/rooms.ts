/**
 * Rooms, resources, Show as and Private in the event editor and the
 * calendar views (card p4-21). See "Directory, rooms and event fields" in
 * docs/02-architecture.md and docs/06-design-system.md.
 */
import type { DirectoryEntry, EventAttendee, ShowAs } from "../bridge";

/** A room or resource booked on an event. */
export interface Room {
  email: string;
  name: string | null;
  /** `location` or `resource`. */
  kind: string;
}

/** True for a room or a resource. */
export function isRoomKind(kind: string | null | undefined): boolean {
  return kind === "location" || kind === "resource";
}

/** The editor's attendees split into people and rooms. */
export function splitAttendees(list: EventAttendee[]): { people: EventAttendee[]; rooms: Room[] } {
  const people: EventAttendee[] = [];
  const rooms: Room[] = [];
  for (const a of list) {
    if (isRoomKind(a.kind)) rooms.push({ email: a.email, name: a.name, kind: a.kind ?? "location" });
    else people.push(a);
  }
  return { people, rooms };
}

/**
 * Rooms and resources of the directory with an address that match every
 * word of `query` (name, address or description), leaving out those already
 * booked.
 */
export function bookable(entries: DirectoryEntry[], query: string, booked: Room[]): DirectoryEntry[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const taken = new Set(booked.map((r) => r.email.toLowerCase()));
  return entries.filter(
    (e) =>
      isRoomKind(e.kind) &&
      e.email !== null &&
      !taken.has(e.email.toLowerCase()) &&
      words.every((w) => `${e.name} ${e.email ?? ""} ${e.description ?? ""}`.toLowerCase().includes(w)),
  );
}

/** The Show as choices: an invitation offers only Free and Busy (D44). */
export function showAsChoices(organizer: boolean): { value: ShowAs; label: string }[] {
  const all: { value: ShowAs; label: string }[] = [
    { value: "free", label: "Free" },
    { value: "tentative", label: "Tentative" },
    { value: "busy", label: "Busy" },
  ];
  return organizer ? all : all.filter((c) => c.value !== "tentative");
}

/**
 * The value the editor starts from: an invitation that is tentative shows
 * Busy, since Tentative is not offered there (and is only saved if changed).
 */
export function initialShowAs(showAs: ShowAs | undefined, organizer: boolean): ShowAs {
  const value = showAs ?? "busy";
  return !organizer && value === "tentative" ? "busy" : value;
}
