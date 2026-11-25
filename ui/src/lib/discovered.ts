/**
 * The rows of the "Mail server found" step of Add account (ux-08; design
 * system, "Add account: mail server found"): Server, Found through and
 * Connection, for JMAP, IMAP + SMTP and POP3 + SMTP. Tested in
 * `ui/tests/discovered.test.mjs`.
 */
import type { DiscoveredServer, FoundServer } from "../bridge";

export interface FoundRow {
  label: string;
  /** One line per server where there are several. */
  lines: string[];
}

const ROLE: Record<FoundServer["role"], string> = {
  jmap: "JMAP",
  imap: "IMAP",
  pop3: "POP3",
  smtp: "SMTP",
};

const SECURITY: Record<FoundServer["security"], string> = {
  https: "HTTPS",
  tls: "TLS",
  starttls: "STARTTLS",
};

/** The servers of a result; a result without them (the web shell) is JMAP at its session address. */
export function serversOf(found: DiscoveredServer): FoundServer[] {
  if (found.servers?.length) return found.servers;
  try {
    const url = new URL(found.sessionUrl);
    if (url.protocol !== "https:") return [];
    return [{ role: "jmap", host: url.hostname, port: url.port ? Number(url.port) : 443, security: "https" }];
  } catch {
    return [];
  }
}

/** The account type in the words of the Add account form: "JMAP", "IMAP + SMTP", "POP3 + SMTP". */
export function kindOf(found: DiscoveredServer): string {
  const servers = serversOf(found);
  const incoming = servers.find((s) => s.role !== "smtp");
  if (!incoming) return "JMAP";
  return servers.some((s) => s.role === "smtp") ? `${ROLE[incoming.role]} + SMTP` : ROLE[incoming.role];
}

function address(s: FoundServer): string {
  if (s.security === "https") return `https://${s.host}${s.port === 443 ? "" : `:${s.port}`}`;
  return `${s.host}:${s.port}`;
}

/** The first letter in upper case: the shell's phrases start a sentence in the middle. */
function sentence(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** The table under "We found <host>". */
export function foundRows(found: DiscoveredServer): FoundRow[] {
  const servers = serversOf(found);
  const several = servers.length > 1;
  const server: FoundRow = {
    label: "Server",
    lines: servers.length
      ? servers.map((s) =>
          several ? `${s.role === "smtp" ? "Outgoing" : "Incoming"} (${ROLE[s.role]}): ${address(s)}` : address(s),
        )
      : [found.host],
  };
  const securities = [...new Set(servers.map((s) => s.security))];
  const connection: FoundRow = {
    label: "Connection",
    lines:
      securities.length === 1 && securities[0]
        ? [`Encrypted (${SECURITY[securities[0]]})`]
        : securities.length
          ? [`Encrypted: ${servers.map((s) => `${SECURITY[s.security]} (${ROLE[s.role]})`).join(", ")}`]
          : ["Encrypted"],
  };
  return [server, { label: "Found through", lines: [sentence(found.via)] }, connection];
}
