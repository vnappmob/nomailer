/**
 * CalDAV and CardDAV accounts (card p5-15, D83): the sentences of the Add
 * account sheet and the Server tab, from what discovery found. Tested in
 * `ui/tests/dav.test.mjs`.
 */
import type { DavDiscovery, DavServers, DavSyncState, DavVia } from "../bridge";

/** The hosts found, without repeats: the calendars' first. */
export function foundHosts(d: Pick<DavDiscovery, "calHost" | "cardHost">): string[] {
  const out: string[] = [];
  for (const h of [d.calHost, d.cardHost]) if (h && !out.includes(h)) out.push(h);
  return out;
}

/** "a" or "a and b". */
export function hostList(hosts: readonly string[]): string {
  return hosts.join(" and ");
}

/** How the server was found, as a sentence. */
export function viaText(via: DavVia | null, domain: string, mailHost: string | null = null): string {
  switch (via) {
    case "srv":
      return `Found through the DNS records of ${domain}.`;
    case "well-known":
      return `Found through the web server of ${domain}.`;
    case "mail-host":
      return mailHost ? `Found through the mail server, ${mailHost}.` : "Found through the mail server.";
    case "manual":
      return "At the server address you entered.";
    default:
      return "";
  }
}

/** Where discovery looked, one line each. */
export function lookedLines(d: Pick<DavDiscovery, "looked">): string[] {
  return d.looked.map((l) => (l.dns ? `DNS records of ${l.dns}` : (l.url ?? ""))).filter((l) => l !== "");
}

/** A server URL as typed: `null` when it may be used, else why not. */
export function urlProblem(text: string): string | null {
  const t = text.trim().toLowerCase();
  if (t === "") return null;
  if (t.startsWith("http://")) return "This address is not secure. Use an address that starts with https://.";
  if (!t.startsWith("https://") || t.length <= "https://".length) return "Enter a server address that starts with https://.";
  return null;
}

/** The Server tab's summary line: "Found from … through …. Calendars and contacts." */
export function serverSummary(dav: DavServers, domain: string): string {
  const groups =
    dav.calendars && dav.contacts ? "Calendars and contacts." : dav.calendars ? "Calendars only." : "Contacts only.";
  const how =
    dav.via === "manual"
      ? "Set up with a server address you entered."
      : `Found from ${dav.address} ${viaText(dav.via, domain).replace(/^Found /, "").replace(/\.$/, "")}.`;
  return `${how} ${groups}`;
}

/** The domain of an address, lower case. */
export function domainOf(address: string): string {
  const at = address.lastIndexOf("@");
  return at < 0 ? "" : address.slice(at + 1).trim().toLowerCase();
}

/** The fields the pairing helpers read. */
interface Pairable {
  id: number;
  name: string;
  username: string;
  colour?: number | null;
  /** The mail account a CalDAV and CardDAV account was found from (`accounts.paired_with`). */
  pairedWith?: number | null;
}

/** The mail account `a` is paired with, when it is one of `all`. */
export function pairedMail<T extends Pairable>(a: Pairable, all: readonly T[]): T | null {
  return a.pairedWith == null ? null : (all.find((m) => m.id === a.pairedWith) ?? null);
}

/**
 * How a group of calendars or address books is headed in Calendar and
 * Contacts (`cal-calendars-dav`): a paired account's under the name,
 * address and colour of its mail account; any other under its own.
 */
export function groupHead(a: Pairable, all: readonly Pairable[]): { id: number; name: string; username: string } {
  const m = pairedMail(a, all);
  return m ? { id: m.id, name: m.name, username: m.username } : { id: a.id, name: a.name, username: a.username };
}

/** `list` with each paired account moved right after its mail account. */
export function withPairs<T extends Pairable>(list: readonly T[]): T[] {
  const out: T[] = [];
  const placed = (a: T) => out.includes(a);
  for (const a of list) {
    if (placed(a) || (a.pairedWith != null && list.some((m) => m.id === a.pairedWith))) continue;
    out.push(a, ...list.filter((p) => p.pairedWith === a.id && !placed(p)));
  }
  for (const a of list) if (!placed(a)) out.push(a);
  return out;
}

/**
 * The line under a CalDAV and CardDAV account's group (`cal-calendars-dav`):
 * "Syncing calendars from dav.example.test…" during its first refresh, "Can't
 * sign in to dav.example.test" (a link to its Server tab) when the server
 * refused the password, otherwise none.
 */
export function syncLine(
  state: DavSyncState | undefined,
  host: string | null | undefined,
  what: "calendars" | "contacts",
): { text: string; error: boolean } | null {
  if (!state || !host) return null;
  if (state.syncing && state.first) return { text: `Syncing ${what} from ${host}…`, error: false };
  if (!state.syncing && state.error === "auth") return { text: `Can't sign in to ${host}`, error: true };
  return null;
}

/** The fields the pairing offer reads of an account. */
interface OfferAccount {
  id: number;
  username: string;
  mail?: boolean;
  parentId?: number | null;
  calendar?: boolean;
  contacts?: boolean;
  signIn?: "server" | "oauth";
  dav?: unknown;
}

/**
 * Whether NoMailer looks for calendars and contacts for a mail account
 * (card p5-15, `settings-dav-found`, `settings-acct-sheet-general-dav`): one
 * of the user's own mail accounts whose server offers neither, which signs
 * in with a password.
 */
export function offersPairing(a: OfferAccount): boolean {
  return a.mail !== false && a.parentId == null && !a.dav && a.calendar === false && a.contacts === false && a.signIn !== "oauth";
}

/**
 * The mail account a CalDAV and CardDAV account added from `address` is
 * paired with (`settings-add-account-dav`): one of the user's own mail
 * accounts with exactly that address, ignoring case; otherwise none.
 */
export function pairingFor<T extends OfferAccount>(address: string, all: readonly T[]): T | null {
  const want = address.trim().toLowerCase();
  if (want === "") return null;
  return all.find((a) => a.mail !== false && a.parentId == null && !a.dav && a.signIn !== "oauth" && a.username.trim().toLowerCase() === want) ?? null;
}

/** The offer's title: what was found. */
export function offerTitle(d: Pick<DavDiscovery, "calHost" | "cardHost">): string {
  if (d.calHost && d.cardHost) return "Calendars and contacts found";
  return d.calHost ? "Calendars found" : "Contacts found";
}

/** The paired CalDAV and CardDAV account of a mail account, when there is one. */
export function pairedOf<T extends { id: number; pairedWith?: number | null }>(mailId: number, all: readonly T[]): T | null {
  return all.find((a) => a.pairedWith === mailId) ?? null;
}

/** The homes as typed differ from those stored (the Server tab's Save). */
export function serversEdited(stored: { calendars: string | null; contacts: string | null }, typed: { calendars: string; contacts: string }): boolean {
  const same = (a: string | null, b: string) => (a ?? "").trim() === b.trim();
  return !same(stored.calendars, typed.calendars) || !same(stored.contacts, typed.contacts);
}
