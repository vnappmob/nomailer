// The manual IMAP and SMTP fields of the account form: defaults and port
// changes that follow the security choice. See "Adding the account" under
// "P5: IMAP account (early, D33)" in the architecture document.

import type { ConnectionSecurity, ImapServers } from "../bridge";

/** The usual port for each server and security. */
export const DEFAULT_PORTS: Record<"imap" | "smtp", Record<ConnectionSecurity, number>> = {
  imap: { tls: 993, starttls: 143 },
  smtp: { tls: 465, starttls: 587 },
};

/** Empty fields with implicit TLS and its ports. */
export function emptyServers(): ImapServers {
  return {
    imapHost: "",
    imapPort: DEFAULT_PORTS.imap.tls,
    imapSecurity: "tls",
    smtpHost: "",
    smtpPort: DEFAULT_PORTS.smtp.tls,
    smtpSecurity: "tls",
  };
}

/**
 * The port after the security changed: a default port follows the choice,
 * a port the user typed stays.
 */
export function portFor(
  kind: "imap" | "smtp",
  security: ConnectionSecurity,
  current: number,
): number {
  const defaults = Object.values(DEFAULT_PORTS[kind]);
  return defaults.includes(current) ? DEFAULT_PORTS[kind][security] : current;
}

/** Host names guessed from the email domain, to fill empty host fields. */
export function guessHosts(email: string): { imap: string; smtp: string } | null {
  const at = email.trim().lastIndexOf("@");
  const domain = at > 0 ? email.trim().slice(at + 1).toLowerCase() : "";
  if (!/^[a-z0-9.-]+\.[a-z0-9-]+$/.test(domain)) return null;
  return { imap: `imap.${domain}`, smtp: `smtp.${domain}` };
}

/**
 * Which host fields still hold the guess put there when discovery found
 * nothing (card p2-auto-01): the form marks those as guesses until the user
 * changes them.
 */
export function guessedFields(
  s: Pick<ImapServers, "imapHost" | "smtpHost">,
  guess: { imap: string; smtp: string } | null,
): { imap: boolean; smtp: boolean } {
  return {
    imap: !!guess && s.imapHost.trim().toLowerCase() === guess.imap,
    smtp: !!guess && s.smtpHost.trim().toLowerCase() === guess.smtp,
  };
}

/** Why the fields cannot be submitted yet, or null when they can. */
export function problem(s: ImapServers): string | null {
  const host = /^[A-Za-z0-9.-]+$|^\[[0-9A-Fa-f:.]+\]$/;
  if (!host.test(s.imapHost.trim())) return "Enter the IMAP server's host name.";
  if (!host.test(s.smtpHost.trim())) return "Enter the SMTP server's host name.";
  for (const port of [s.imapPort, s.smtpPort]) {
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      return "Ports are numbers from 1 to 65535.";
    }
  }
  return null;
}
