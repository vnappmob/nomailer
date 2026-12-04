// What the Calendar and Contacts lists show under the group of an account
// that has no calendars or address books in the app (card ux-80; design
// `cal-dav-empty`, `contacts-dav-empty`, `cal-dav-sync-error`): the error of
// the last refresh, an empty state with Create, or nothing (the account is
// then named in the faint line at the foot of the list).
import type { DavSyncState, RefusedCreate } from "../bridge";

/** An action under the block's text. */
export type EmptyAction = "password" | "retry" | "server" | "report" | "create";

export interface EmptyBlock {
  /** `checking` shows a spinner; `error` is red with an icon and `role="alert"`. */
  tone: "plain" | "checking" | "error";
  text: string;
  actions: { action: EmptyAction; label: string }[];
  /** Refused creates, each a red line with Try again. */
  refused: RefusedCreate[];
}

export type EmptyKind = "calendar" | "contacts";

function plural(kind: EmptyKind): string {
  return kind === "calendar" ? "calendars" : "address books";
}

/** "Create a calendar…" / "Create an address book…". */
export function createLabel(kind: EmptyKind): string {
  return kind === "calendar" ? "Create a calendar…" : "Create an address book…";
}

/** "10:38": the time of a check, in the viewer's locale and zone. */
export function checkedTime(ms: number, locale?: string): string {
  return new Date(ms).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
}

/**
 * The block under an account's group that has no collection of `kind` in
 * the app, or null when the account gets no group. `host` is the account's
 * server; `canCreate` its capability to create one (never a protocol name).
 */
export function emptyBlock(opts: {
  kind: EmptyKind;
  host: string | null | undefined;
  state: DavSyncState | undefined;
  canCreate: boolean;
  refused: readonly RefusedCreate[];
  locale?: string;
}): EmptyBlock | null {
  const { kind, host, state, canCreate, locale } = opts;
  if (!host) return null;
  const refused = opts.refused.filter((r) => r.kind === kind);
  const checked = state?.checkedAt != null ? ` Checked ${checkedTime(state.checkedAt, locale)}.` : "";
  if (state?.syncing) {
    // Try again after an error, or the first refresh of a new account.
    const text = state.error ? `Checking ${host}…` : `Syncing ${kind === "calendar" ? "calendars" : "contacts"} from ${host}…`;
    return { tone: "checking", text, actions: [], refused: [] };
  }
  if (state?.error && !state.syncing) {
    if (state.error === "auth") {
      return {
        tone: "error",
        text: `Can't sign in to ${host}. The server refused the password.`,
        actions: [{ action: "password", label: "Update password…" }],
        refused: [],
      };
    }
    if (state.error === "network") {
      return {
        tone: "error",
        text: `Can't connect to ${host}.${checked}`,
        actions: [
          { action: "retry", label: "Try again" },
          { action: "server", label: "Server settings…" },
        ],
        refused: [],
      };
    }
    return {
      tone: "error",
      text: `${host} answered with an error.${checked}`,
      actions: [
        { action: "retry", label: "Try again" },
        { action: "report", label: "Report a problem…" },
      ],
      refused: [],
    };
  }
  if (!canCreate && refused.length === 0) return null;
  return {
    tone: "plain",
    text: `No ${plural(kind)} on ${host} yet.`,
    actions: canCreate ? [{ action: "create", label: createLabel(kind) }] : [],
    refused,
  };
}

/** "Couldn't create Calendar: the server does not allow it." */
export function refusedText(r: RefusedCreate): string {
  return `Couldn't create ${r.name}${r.reason ? `: ${r.reason}` : ""}.`;
}

/** The line of a collection being created: "Creating…" or, offline, "Waiting to create Calendar on <host>". */
export function creatingText(c: { name: string; creating?: boolean; waiting?: boolean }, host: string | null | undefined): string | null {
  if (c.waiting) return host ? `Waiting to create ${c.name} on ${host}` : `Waiting to create ${c.name}`;
  if (c.creating) return "Creating…";
  return null;
}

/** The accessible name of the block: "Personal: no calendars on <host>". */
export function blockLabel(account: string, kind: EmptyKind, host: string): string {
  return `${account}: no ${plural(kind)} on ${host}`;
}

/** The default name in the create dialog. */
export function defaultName(kind: EmptyKind): string {
  return kind === "calendar" ? "Calendar" : "Contacts";
}

/**
 * The colour the create dialog picks first: the first of the palette no
 * calendar of the account uses yet, else the first.
 */
export function nextColour(palette: readonly string[], used: readonly (string | null | undefined)[]): string {
  const taken = new Set(used.filter((c): c is string => !!c).map((c) => c.toLowerCase()));
  return palette.find((c) => !taken.has(c.toLowerCase())) ?? palette[0] ?? "#0f766e";
}
