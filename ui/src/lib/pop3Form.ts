// The manual POP3 and SMTP fields of the account form: defaults, port
// changes that follow the security choice, and the leave-on-server setting.
// See "Adding the account" under "P6: POP3 account (early, D34)" in the
// architecture document.

import type { ConnectionSecurity, Pop3Servers } from "../bridge";

/** The usual port for each server and security. */
export const DEFAULT_PORTS: Record<"pop" | "smtp", Record<ConnectionSecurity, number>> = {
  pop: { tls: 995, starttls: 110 },
  smtp: { tls: 465, starttls: 587 },
};

/** Empty fields with implicit TLS and its ports; messages stay on the server. */
export function emptyPop3Servers(): Pop3Servers {
  return {
    popHost: "",
    popPort: DEFAULT_PORTS.pop.tls,
    popSecurity: "tls",
    smtpHost: "",
    smtpPort: DEFAULT_PORTS.smtp.tls,
    smtpSecurity: "tls",
    leaveOnServer: true,
    leaveDays: 0,
  };
}

/**
 * The port after the security changed: a default port follows the choice,
 * a port the user typed stays.
 */
export function portFor(
  kind: "pop" | "smtp",
  security: ConnectionSecurity,
  current: number,
): number {
  const defaults = Object.values(DEFAULT_PORTS[kind]);
  return defaults.includes(current) ? DEFAULT_PORTS[kind][security] : current;
}

/** Host names guessed from the email domain, to fill empty host fields. */
export function guessHosts(email: string): { pop: string; smtp: string } | null {
  const at = email.trim().lastIndexOf("@");
  const domain = at > 0 ? email.trim().slice(at + 1).toLowerCase() : "";
  if (!/^[a-z0-9.-]+\.[a-z0-9-]+$/.test(domain)) return null;
  return { pop: `pop.${domain}`, smtp: `smtp.${domain}` };
}

/** Why the fields cannot be submitted yet, or null when they can. */
export function problem(s: Pop3Servers): string | null {
  const host = /^[A-Za-z0-9.-]+$|^\[[0-9A-Fa-f:.]+\]$/;
  if (!host.test(s.popHost.trim())) return "Enter the POP3 server's host name.";
  if (!host.test(s.smtpHost.trim())) return "Enter the SMTP server's host name.";
  for (const port of [s.popPort, s.smtpPort]) {
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      return "Ports are numbers from 1 to 65535.";
    }
  }
  if (s.leaveOnServer && (!Number.isInteger(s.leaveDays) || s.leaveDays < 0 || s.leaveDays > 3650)) {
    return "Enter a number of days from 1 to 3650, or 0 to keep messages on the server.";
  }
  return null;
}
