// What the mail view tells the user about errors and changes that were not
// saved (ux-03, mockup "mail-error"; error kinds since ux-05). See "Errors
// and changes not saved" in docs/06-design-system.md and "Sign-in errors,
// stored passwords and refused changes" in docs/02-architecture.md.

import type { ErrorKind, FailedChange, OutboxItem, SettingsPage } from "../bridge";

const KINDS: readonly string[] = ["auth", "network", "server", "other"];

/**
 * The kind of a caught bridge error (a `BridgeError` has one); `other` for
 * anything without one. Read by shape, so this module imports no code.
 */
export function errorKindOf(e: unknown): ErrorKind {
  const kind = typeof e === "object" && e !== null ? (e as { kind?: unknown }).kind : undefined;
  return typeof kind === "string" && KINDS.includes(kind) ? (kind as ErrorKind) : "other";
}

/** The last sync's failure, as the bridge reports it. */
export interface SyncFailure {
  kind: ErrorKind;
  message: string;
}

/**
 * Whether the account cannot sign in: the last sync, or a queued change that
 * is still waiting, failed because the server refused the credentials.
 */
export function signInNeeded(syncError: SyncFailure | null, outbox: OutboxItem[], failed: FailedChange[]): boolean {
  return syncError?.kind === "auth" || outbox.some((o) => o.errorKind === "auth") || failed.some((f) => f.errorKind === "auth");
}

/** What a failed sync left for the status bar and the banner. */
export function syncFailure(e: unknown): SyncFailure {
  return { kind: errorKindOf(e), message: e instanceof Error ? e.message : String(e) };
}

/** The Settings page that opens the account's password field. */
export function passwordPage(accountId: number): SettingsPage {
  return `password-${accountId}`;
}

/** The account whose password field a Settings page opens, or null. */
export function passwordTarget(page: string): number | null {
  const m = /^password-(\d{1,15})$/.exec(page);
  return m ? Number(m[1]) : null;
}

/** The Settings page that opens "Change account settings" of the account (card ux-41). */
export function serverPage(accountId: number): SettingsPage {
  return `server-${accountId}`;
}

/** The account whose "Change account settings" a Settings page opens, or null. */
export function serverTarget(page: string): number | null {
  const m = /^server-(\d{1,15})$/.exec(page);
  return m ? Number(m[1]) : null;
}

/** The Settings page that opens the account's details on the General tab (card ux-71). */
export function detailsPage(accountId: number): SettingsPage {
  return `details-${accountId}`;
}

/** The account whose details a Settings page opens on General, or null. */
export function detailsTarget(page: string): number | null {
  const m = /^details-(\d{1,15})$/.exec(page);
  return m ? Number(m[1]) : null;
}

/** The Settings pages that act on one account's mail and can be opened on a given account (D50). */
export type AccountMailPage = "rules" | "auto-replies";

/** A mail page of Settings opened on an account: the selected folder's (D50). */
export function accountPage(page: AccountMailPage, accountId: number): SettingsPage {
  return `${page}-${accountId}`;
}

/** The page and account a Settings page such as "rules-3" names, or null. */
export function accountPageTarget(page: string): { page: AccountMailPage; accountId: number } | null {
  const m = /^(rules|auto-replies)-(\d{1,15})$/.exec(page);
  return m ? { page: m[1] as AccountMailPage, accountId: Number(m[2]) } : null;
}

/** What the password field says when the update failed. */
export function passwordFailure(e: unknown): string {
  if (errorKindOf(e) === "auth") return "The server did not accept this password. Check it and try again.";
  return e instanceof Error ? e.message : String(e);
}

/** One line of the "could not be saved" notice above the message list. */
export interface UnsavedChange {
  key: string;
  /** What happened, in a sentence. */
  text: string;
  /** Makes the change or the draft's save or send again. */
  retry: ChangeRef;
  discard: ChangeRef;
}

/** A refused change (Retry and Discard act on its account) or a draft. */
export type ChangeRef = { kind: "change"; operationId: number; accountId?: number } | { kind: "draft"; draftId: number };

/** A refused change or an outbox item, with its account when the lists of several accounts were joined (D50). */
type WithAccount = { accountId?: number };

function quoted(subject: string | null | undefined): string {
  const s = (subject ?? "").trim();
  return `“${s === "" ? "(no subject)" : s}”`;
}

/**
 * The changes that could not be saved: changes the server refused (their
 * effect is already undone; Retry makes them again) and drafts whose save or
 * send was refused (as in the Outbox). Each offers Retry and Discard. With
 * several accounts, `accountName` gives the name each line starts with
 * (null: none).
 */
export function unsavedChanges(
  failed: (FailedChange & WithAccount)[],
  outbox: (OutboxItem & WithAccount)[],
  accountName: (id: number) => string | null = () => null,
): UnsavedChange[] {
  const named = (item: WithAccount, text: string) => {
    const name = item.accountId === undefined ? null : accountName(item.accountId);
    return name === null ? text : `${name}: ${text}`;
  };
  const changes: UnsavedChange[] = failed.map((f) => {
    const ref: ChangeRef =
      f.accountId === undefined
        ? { kind: "change", operationId: f.operationId }
        : { kind: "change", operationId: f.operationId, accountId: f.accountId };
    return {
      key: `change-${f.operationId}`,
      text: named(f, `${f.action}: ${quoted(f.subject)}. The server refused the change, so it was undone.`),
      retry: ref,
      discard: ref,
    };
  });
  const drafts: UnsavedChange[] = outbox
    .filter((o) => o.failed)
    .map((o) => ({
      key: `draft-${o.draftId}`,
      text: named(
        o,
        o.sending
          ? `${quoted(o.subject)} was not sent. It is kept in the Outbox.`
          : `The draft ${quoted(o.subject)} was not saved on the server. It is kept on this computer.`,
      ),
      retry: { kind: "draft", draftId: o.draftId },
      discard: { kind: "draft", draftId: o.draftId },
    }));
  return [...changes, ...drafts];
}

/** "1 change could not be saved" / "3 changes could not be saved". */
export function unsavedTitle(count: number): string {
  return count === 1 ? "1 change could not be saved" : `${count} changes could not be saved`;
}
