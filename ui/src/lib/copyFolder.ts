/**
 * Copying a folder to another of the user's accounts (card ux-61, D66):
 * which accounts a copy may go to, the subfolders that come along, and
 * whether a folder's message list is complete enough to copy. The copy
 * itself runs in the shell as an import job. See "Copying a folder to
 * another account" in the architecture document. Tested in
 * `ui/tests/copyFolder.test.mjs`.
 */
import type { Account, Mailbox } from "../bridge";

type Listed = Pick<Account, "id" | "parentId" | "mail">;

/** An own account (not linked) that provides mail. */
export function ownMailAccount(a: Listed): boolean {
  return a.parentId == null && a.mail !== false;
}

/** The accounts a folder of `source` may be copied to: the user's other own accounts with mail. */
export function copyTargets<T extends Listed>(accounts: readonly T[], source: number): T[] {
  return accounts.filter((a) => a.id !== source && ownMailAccount(a));
}

/** Whether a folder of `owner` offers "Copy to account…": an own mail account, and another to copy to. */
export function canCopyFolder(accounts: readonly Listed[], owner: Listed | null | undefined): boolean {
  return !!owner && ownMailAccount(owner) && copyTargets(accounts, owner.id).length > 0;
}

/** The folders below `folder`, at any depth. */
export function descendants(mailboxes: readonly Mailbox[], folder: Mailbox): Mailbox[] {
  const out: Mailbox[] = [];
  const seen = new Set([folder.id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const m of mailboxes) {
      if (m.parentId !== null && seen.has(m.parentId) && !seen.has(m.id)) {
        seen.add(m.id);
        out.push(m);
        grew = true;
      }
    }
  }
  return out;
}

/** Names of the folders whose message list is still being downloaded (D49): they cannot be copied yet. */
export function stillListing(folders: readonly Mailbox[]): string[] {
  return folders.filter((m) => !m.local && m.backfill != null && !m.backfill.done).map((m) => m.name);
}

/**
 * Whether a folder dragged from the open account may be dropped on `target`
 * of `targetAccount` as a copy: another own account with mail, onto a
 * server folder (or the header, `null`).
 */
export function acceptsCopy(
  accounts: readonly Listed[],
  sourceAccount: number,
  targetAccount: number,
  target: Mailbox | null,
): boolean {
  const owner = accounts.find((a) => a.id === targetAccount);
  if (!owner || targetAccount === sourceAccount || !ownMailAccount(owner)) return false;
  if (target === null) return true;
  return !target.local && !target.readOnly && (!target.rights || target.rights.includes("mayCreateChild"));
}
