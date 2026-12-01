/**
 * Where the user can create folders (card ux-74; the dialog is card p6-03's).
 * The decision comes from what the account and the folder report, never from
 * the protocol: `canCreateFolders` of the account, and for a subfolder the
 * folder's own rights.
 */
import type { Account, Mailbox } from "../bridge";

/** The account can have folders created on it; an account without mail cannot. */
export function accountCreatesFolders(a: Pick<Account, "mail" | "canCreateFolders">): boolean {
  return a.mail !== false && a.canCreateFolders !== false;
}

/**
 * "New folder…" on an account's header: a top-level folder. Another user's
 * (linked) account only takes folders inside a folder they share with the
 * right, so it has no top level.
 */
export function canCreateTopLevel(a: Pick<Account, "mail" | "canCreateFolders" | "parentId">): boolean {
  return accountCreatesFolders(a) && a.parentId == null;
}

/**
 * "New subfolder…" on a folder: not in the folders kept only on this
 * computer after an account changed, and not where the server's rights for
 * the folder, when it reports any, leave out creating children.
 */
export function canCreateSubfolder(
  a: Pick<Account, "mail" | "canCreateFolders">,
  m: Pick<Mailbox, "local" | "rights">,
): boolean {
  if (!accountCreatesFolders(a) || m.local) return false;
  return m.rights == null || m.rights.includes("mayCreateChild");
}
