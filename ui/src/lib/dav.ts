/**
 * CalDAV and CardDAV accounts (card p5-15, D83): the sentences of the Add
 * account sheet and the Server tab, from what discovery found. Tested in
 * `ui/tests/dav.test.mjs`.
 */
import type { DavDiscovery, DavServers, DavVia } from "../bridge";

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
