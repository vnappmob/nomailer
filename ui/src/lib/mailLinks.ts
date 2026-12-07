/**
 * Links of message bodies (card ux-101, D97; screens `lnk-*` of the Design
 * Reference): which links the window shows, what the hover chip says, and
 * the lines of the warning before a suspicious link opens. The core decides
 * what is suspicious; this module only reads its answer. Hosts and user
 * names come from the message and are shown as text, never as markup.
 */
import type { LinkReason, MessageLink } from "../bridge";

/** The host of the core's stand-in addresses. */
export const WARN_HOST = "nomailer-link.invalid";

/** The id of a stand-in address, or null for any other `href`. Mirrors `links::warning_id` in the core. */
export function warningId(href: string): string | null {
  const m = /^https:\/\/nomailer-link\.invalid\/([0-9a-f]{16})$/.exec(href);
  return m ? m[1]! : null;
}

// ---- the window's links ------------------------------------------------------

/** Links of the messages this window shows, by `href`, with how many messages list each. */
const shown = new Map<string, { link: MessageLink; count: number }>();

/**
 * Adds a message's links to the window's list; the returned function takes
 * them out again (call it when the message is no longer shown).
 */
export function showLinks(links: MessageLink[] | undefined | null): () => void {
  const added = [...(links ?? [])];
  for (const link of added) {
    const entry = shown.get(link.href);
    if (entry) entry.count += 1;
    else shown.set(link.href, { link, count: 1 });
  }
  return () => {
    for (const link of added) {
      const entry = shown.get(link.href);
      if (!entry) continue;
      entry.count -= 1;
      if (entry.count <= 0) shown.delete(link.href);
    }
  };
}

/** A link of a shown message by its `href` as the document carries it. */
export function linkByHref(href: string): MessageLink | null {
  return shown.get(href)?.link ?? null;
}

/** A suspicious link of a shown message by the id of its stand-in address; null when no shown message lists it. */
export function linkById(id: string): MessageLink | null {
  const link = linkByHref(`https://${WARN_HOST}/${id}`);
  return link && link.reasons.length > 0 ? link : null;
}

// ---- hosts --------------------------------------------------------------------

/** A host split for display: the part before the registrable domain, and the registrable domain (bold). */
export interface HostParts {
  sub: string;
  reg: string;
}

/** The host of a link with its registrable domain apart, as browsers show it; an IP address is all bold. */
export function hostParts(link: Pick<MessageLink, "host" | "registrable">): HostParts {
  const reg = link.registrable;
  if (reg && link.host.endsWith(reg) && (link.host.length === reg.length || link.host[link.host.length - reg.length - 1] === ".")) {
    return { sub: link.host.slice(0, link.host.length - reg.length), reg };
  }
  return { sub: "", reg: link.host };
}

/**
 * What the hover chip shows for a link: the address as people read it (the
 * host decoded and its registrable domain bold), split around the host.
 */
export interface ChipText {
  before: string;
  host: HostParts | null;
  after: string;
  suspicious: boolean;
}

/** The chip for an `href` of a message frame. */
export function chipText(href: string): ChipText | null {
  if (!href || href.startsWith("#")) return null;
  const link = linkByHref(href);
  if (link) return chipForLink(link);
  // A stand-in address that no shown message lists says nothing useful.
  if (warningId(href) !== null) return null;
  if (/^mailto:/i.test(href)) {
    const address = mailtoAddress(href);
    return address ? { before: `Email ${address}`, host: null, after: "", suspicious: false } : null;
  }
  return { before: href, host: null, after: "", suspicious: false };
}

/** The chip for a listed link. */
export function chipForLink(link: MessageLink): ChipText {
  const suspicious = link.reasons.length > 0;
  const at = link.url.indexOf(link.asciiHost, link.url.indexOf("//") + 2);
  if (at < 0) return { before: link.url, host: null, after: "", suspicious };
  return {
    before: link.url.slice(0, at),
    host: hostParts(link),
    after: link.url.slice(at + link.asciiHost.length),
    suspicious,
  };
}

/** The recipients of a `mailto:` address, decoded, without its fields. */
export function mailtoAddress(href: string): string {
  const rest = href.replace(/^mailto:/i, "").split("?")[0] ?? "";
  try {
    return decodeURIComponent(rest);
  } catch {
    return rest;
  }
}

// ---- the warning -----------------------------------------------------------------

/** The warning's lines, one per reason, in the core's order (4, 1, 2, 3, 5). Exact text of `lnk-warn-variants`. */
export function reasonLines(link: MessageLink): string[] {
  const order: LinkReason[] = ["userinfo", "mismatch", "numeric", "punycode", "junk"];
  return order
    .filter((r) => link.reasons.includes(r))
    .map((r) => {
      switch (r) {
        case "userinfo":
          return `The address begins with “${link.userinfo ?? ""}@”. Browsers ignore everything before the @, so the link really opens ${link.host}.`;
        case "mismatch":
          return `The link text shows ${link.shownHost ?? ""}, but the link opens a different site.`;
        case "numeric":
          return "The link opens a numeric address instead of a named site. Companies rarely send links like this.";
        case "punycode":
          return "The address uses letters from another alphabet that look like ordinary letters, so it can imitate a site you know.";
        case "junk":
          return "This message is in Junk Email.";
      }
    });
}

export const WARNING_TITLE = "This link looks suspicious";
export const WARNING_HINT = "If you are not sure, don't open it. To visit the site, type its address in your browser yourself.";
export const CHECK_PILL = "Check before opening";
export const LINK_COPIED = "Link copied";
