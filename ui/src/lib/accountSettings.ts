/**
 * "Change account settings…" (card ux-41, D51, slice 1): the form's labels,
 * the "Was …" hints for changed fields, the defaults when the server type
 * changes, whether Save may be offered, and the wording of a test's result.
 * The shell splits and joins the stored address; nothing here parses it.
 * See "Changing an account's settings" in the architecture document.
 * Tested in `ui/tests/accountSettings.test.mjs`.
 */
import type {
  ConnectionSecurity,
  ConnectionSettings,
  RepairReport,
  RepairRow,
  ServerCheck,
  ServerFields,
  ServerKind,
  SettingsTestReport,
} from "../bridge";

/** The server type select's labels, as in the add-account form. */
export const KIND_LABEL: Record<ServerKind, string> = {
  jmap: "JMAP",
  imap: "IMAP and SMTP",
  pop3: "POP3 and SMTP",
};

/** Short names of the types, for sentences. */
export const KIND_SHORT: Record<ServerKind, string> = {
  jmap: "JMAP",
  imap: "IMAP",
  pop3: "POP3",
};

export const SECURITY_LABEL: Record<ConnectionSecurity | "https", string> = {
  tls: "SSL/TLS",
  starttls: "STARTTLS",
  https: "HTTPS",
};

/** The usual ports of each server and security. */
const PORTS: Record<
  "imap" | "pop3" | "smtp",
  Record<ConnectionSecurity, number>
> = {
  imap: { tls: 993, starttls: 143 },
  pop3: { tls: 995, starttls: 110 },
  smtp: { tls: 465, starttls: 587 },
};

/** The incoming server's protocol for a type with two servers. */
export function incomingOf(kind: ServerKind): "imap" | "pop3" {
  return kind === "pop3" ? "pop3" : "imap";
}

/**
 * The port after the security changed: a usual port follows the choice, a
 * port the user typed stays.
 */
export function portFor(
  server: "imap" | "pop3" | "smtp",
  security: ConnectionSecurity,
  current: number,
): number {
  return Object.values(PORTS[server]).includes(current)
    ? PORTS[server][security]
    : current;
}

function emptyServer(server: "imap" | "pop3" | "smtp"): ServerFields {
  return { host: "", port: PORTS[server].tls, security: "tls" };
}

/**
 * The form after the server type changed: the fields of the new type, kept
 * from the stored settings when they are of that type, else empty with the
 * usual ports. The user name and the sending address carry over.
 */
export function withKind(
  current: ConnectionSettings,
  stored: ConnectionSettings,
  kind: ServerKind,
): ConnectionSettings {
  if (kind === stored.kind)
    return structuredClone({
      ...stored,
      username: current.username,
      email: current.email || stored.email,
    });
  const address =
    current.email || (current.username.includes("@") ? current.username : "");
  if (kind === "jmap") {
    return {
      ...current,
      kind,
      server: "",
      email: "",
      incoming: null,
      outgoing: null,
      leaveOnServer: false,
      leaveDays: 0,
    };
  }
  return {
    ...current,
    kind,
    server: "",
    email: address,
    incoming: emptyServer(incomingOf(kind)),
    outgoing: current.outgoing ? { ...current.outgoing } : emptyServer("smtp"),
    leaveOnServer: kind === "pop3",
    leaveDays: 0,
  };
}

function describe(s: ServerFields): string {
  return `${s.host}:${s.port} · ${SECURITY_LABEL[s.security]}`;
}

/** "Was …" under a server's fields that changed: the old host alone when only it changed. */
export function serverWas(
  stored: ServerFields | null,
  now: ServerFields | null,
): string | null {
  if (!stored || !now) return null;
  const host =
    stored.host.trim().toLowerCase() !== now.host.trim().toLowerCase();
  const rest = stored.port !== now.port || stored.security !== now.security;
  if (!host && !rest) return null;
  return `Was ${host && !rest ? stored.host : describe(stored)}`;
}

/** "Was …" under a text field that changed. */
export function textWas(stored: string, now: string): string | null {
  return stored.trim() === now.trim() || stored.trim() === ""
    ? null
    : `Was ${stored}`;
}

/** Why the form cannot be tested yet, or null when it can. */
export function problem(s: ConnectionSettings): string | null {
  if (s.kind === "jmap") {
    if (s.server.trim() === "") return "Enter the server address.";
    if (!/^https?:\/\//i.test(s.server.trim()))
      return "Enter an address that starts with https://.";
    if (s.username.trim() === "") return "Enter the user name.";
    return null;
  }
  const host = /^[A-Za-z0-9.-]+$|^\[[0-9A-Fa-f:.]+\]$/;
  const incoming = KIND_SHORT[s.kind];
  if (!s.incoming || !host.test(s.incoming.host.trim()))
    return `Enter the ${incoming} server's host name.`;
  if (!s.outgoing || !host.test(s.outgoing.host.trim()))
    return "Enter the SMTP server's host name.";
  for (const port of [s.incoming.port, s.outgoing.port]) {
    if (!Number.isInteger(port) || port < 1 || port > 65535)
      return "Ports are numbers from 1 to 65535.";
  }
  if (!/^[^\s@]+@[^\s@]+$/.test(s.email.trim()))
    return "Enter the sending address, for example name@example.test.";
  if (
    s.kind === "pop3" &&
    s.leaveOnServer &&
    (!Number.isInteger(s.leaveDays) || s.leaveDays < 0 || s.leaveDays > 3650)
  ) {
    return "Enter a number of days from 1 to 3650, or 0 to keep messages on the server.";
  }
  return null;
}

/**
 * What a test was run with, to tell whether the form still holds it: Save
 * is offered only for exactly the values that passed. Whitespace around
 * text fields does not count.
 */
export function testedKey(s: ConnectionSettings, password: string): string {
  const trim = (f: ServerFields | null) =>
    f
      ? {
          host: f.host.trim().toLowerCase(),
          port: Number(f.port),
          security: f.security,
        }
      : null;
  return JSON.stringify([
    s.kind,
    s.server.trim(),
    s.username.trim(),
    s.email.trim(),
    trim(s.incoming),
    trim(s.outgoing),
    s.kind === "pop3" ? [s.leaveOnServer, Number(s.leaveDays)] : null,
    password,
  ]);
}

/** Whether nothing differs from the stored settings (Save would change nothing but the password). */
export function unchanged(
  stored: ConnectionSettings,
  now: ConnectionSettings,
): boolean {
  return testedKey(stored, "") === testedKey(now, "");
}

/** The role's name in the result, with the protocol. */
export function serverLabel(c: Pick<ServerCheck, "role" | "protocol">): string {
  if (c.role === "server") return "Server (JMAP)";
  return `${c.role === "incoming" ? "Incoming" : "Outgoing"} (${c.protocol})`;
}

/** The line of a server: host, port and security. */
export function serverLine(c: ServerCheck): string {
  return c.security === "https"
    ? c.host + (c.port === 443 ? "" : `:${c.port}`)
    : `${c.host}:${c.port} · ${SECURITY_LABEL[c.security]}`;
}

/** What a failed server's row says in its last column. */
export function failureWord(c: ServerCheck): string {
  switch (c.kind) {
    case "auth":
      return "Refused";
    case "network":
      return "Not reached";
    case "tls":
      return "Not secured";
    default:
      return "Failed";
  }
}

/** The result box's title. */
export function resultTitle(r: SettingsTestReport): string {
  const failed = r.servers.filter((s) => !s.signedIn);
  if (failed.length === 0)
    return r.servers.length > 1
      ? "Signed in to both servers"
      : "Signed in to the server";
  if (failed.length > 1) return "Couldn't sign in to either server";
  return `Couldn't sign in to the ${failed[0]!.protocol} server`;
}

/** Which of the form's fields a failed server points at, to mark them. */
export type FieldRef =
  | `${"incoming" | "outgoing"}.${"host" | "port" | "security"}`
  | "server"
  | "username"
  | "password";

export function fieldsAt(c: ServerCheck): FieldRef[] {
  if (c.signedIn) return [];
  const side = c.role === "outgoing" ? "outgoing" : "incoming";
  switch (c.kind) {
    case "auth":
      return ["password"];
    case "network":
      return c.role === "server"
        ? ["server"]
        : [`${side}.host`, `${side}.port`];
    case "tls":
      return [`${side}.security`, `${side}.port`];
    default:
      return c.role === "server" ? ["server"] : [];
  }
}

/** The verdict under a passed sign-in, or null while there is none. */
export function verdictText(
  r: SettingsTestReport,
  from: ServerKind,
  to: ServerKind,
): { title: string; text: string } | null {
  switch (r.verdict) {
    case "same":
      return {
        title: "Same mailbox.",
        text: "NoMailer reconnects; nothing is downloaded again.",
      };
    case "moved":
      if (r.restartDownloads)
        return {
          title: "This is a different POP3 mailbox.",
          text: "The mail on this computer stays. Save asks whether to download only new mail or everything on the new server.",
        };
      if (r.movedBecause === "protocol")
        return {
          title: `Changing from ${KIND_SHORT[from]} to ${KIND_SHORT[to]}.`,
          text: "Save shows what is kept and downloads this account's mail again from the new server.",
        };
      return {
        title: "This is a different mailbox.",
        text:
          r.movedBecause === "nothing"
            ? "There is nothing on this computer to compare it with. Save shows what is kept and downloads the mail from the new server."
            : "Save shows what is kept and downloads this account's mail again from the new server.",
      };
    default:
      return null;
  }
}

/** What the account gains or loses with the new server, in sentences. */
export function capabilityLines(r: SettingsTestReport): string[] {
  const list = (names: string[]) =>
    names.length <= 1
      ? (names[0] ?? "")
      : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  const out: string[] = [];
  if (r.gained.length > 0)
    out.push(`The new server also offers ${list(r.gained)}.`);
  if (r.lost.length > 0)
    out.push(`The new server doesn't offer ${list(r.lost)}.`);
  return out;
}

// ---- Repair (slice 2) ----

/** The labels of the comparison table's rows. */
export const REPAIR_LABEL: Record<RepairRow["key"], string> = {
  kind: "Server type",
  server: "Server",
  security: "Port and security",
  outgoing: "Outgoing server",
  outgoingSecurity: "Outgoing port and security",
};

/** The domain of an address, for the sentences of Repair. */
export function addressDomain(address: string): string {
  return address.slice(address.lastIndexOf("@") + 1);
}

/** A value of the table as shown: the shell's `993 · tls` as `993 · SSL/TLS`. */
export function repairValue(v: string): string {
  return v.replace(/ · (tls|starttls|https)$/, (_m, s: "tls" | "starttls" | "https") => ` · ${SECURITY_LABEL[s]}`);
}

/**
 * The rows to show: a row where neither side has a value (the outgoing
 * server of a JMAP account on both sides) is left out.
 */
export function visibleRows(rows: RepairRow[]): RepairRow[] {
  return rows.filter((r) => r.current !== "\u2014" || r.found !== "\u2014");
}

/** The sentence under the table, and the button it offers, by outcome. */
export function repairVerdict(r: RepairReport): { title: string; text: string; action: string | null } {
  const domain = addressDomain(r.address);
  switch (r.outcome) {
    case "match":
      return { title: `Your settings match what ${domain} publishes.`, text: "", action: null };
    case "differs":
      return {
        title: `${domain} publishes different settings.`,
        text: "Nothing changes until you test and save them.",
        action: "Use these settings",
      };
    case "jmap":
      return {
        title: `${domain} now offers a JMAP server.`,
        text: "Switching to it downloads this account's mail again; the form tests the new server first.",
        action: "Switch to JMAP\u2026",
      };
    default:
      return {
        title: `${domain} publishes no settings.`,
        text: "Its JMAP, IMAP and SMTP records and autoconfig files were looked up, and none was found. Change the settings by hand if your provider gave you new ones.",
        action: null,
      };
  }
}

// ---- Switching to a moved mailbox (slices 3 to 5) ----

/** A count of messages for people: "1 message", "4,212 messages". */
export function messages(n: number): string {
  return `${n.toLocaleString("en-US")} ${n === 1 ? "message" : "messages"}`;
}

/** The "Kept" group of the confirmation (D51, "Confirmation"). */
export function keptLines(r: SettingsTestReport): string[] {
  const out = ["The account's name, colour, signatures and categories", "Drafts and the Outbox"];
  if (r.localMail && r.localMail.count > 0) {
    out.push(
      r.localMail.fromDownloads
        ? `The ${messages(r.localMail.count)} on this computer, as folders under "On this computer"`
        : `The ${messages(r.localMail.count)} in "On this computer"`,
    );
  }
  return out;
}

/** The "Downloaded again" group: folders and messages, and calendars and contacts when offered. */
export function downloadedLines(r: SettingsTestReport, fileSize: (n: number) => string): string[] {
  const size = r.storedBytes && r.storedBytes > 0 ? ` (${fileSize(r.storedBytes)} stored now)` : "";
  const out = [`Folders and messages${size}; message contents follow the download settings of the account`];
  if (r.gained.includes("Calendars") || r.gained.includes("Contacts") || !r.lost.includes("Calendars"))
    out.push("Calendars and contacts, when the new server offers them");
  return out;
}

/** The warnings of the confirmation, by what the queue holds. */
export function switchWarnings(r: SettingsTestReport): string[] {
  const out: string[] = [];
  const p = r.pending;
  if (p && p.heldSends > 0)
    out.push(
      `${p.heldSends === 1 ? "One message waits" : `${p.heldSends} messages wait`} on the old server to be sent later. NoMailer cancels ${p.heldSends === 1 ? "it" : "them"} there and sends ${p.heldSends === 1 ? "it" : "them"} from the new server at the same time; if the old server can't be reached, ${p.heldSends === 1 ? "it stays" : "they stay"} in the Outbox and the old server may still send ${p.heldSends === 1 ? "it" : "them"}.`,
    );
  if (p && p.unconfirmedSends > 0)
    out.push(
      `${p.unconfirmedSends === 1 ? "One message" : `${p.unconfirmedSends} messages`} may have been sent by the old server; ${p.unconfirmedSends === 1 ? "it stays" : "they stay"} in the Outbox for you to check.`,
    );
  out.push(
    "Mail that is only on the old server is not copied. Check that the move of the mailbox is complete before switching.",
  );
  return out;
}
