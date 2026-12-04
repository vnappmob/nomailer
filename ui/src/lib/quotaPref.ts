/**
 * Whether the folder pane shows an account's mailbox space as a ring at the end
 * of its header (cards ux-70, ux-71 and ux-79; mockups `mail-acct-quota` and
 * `settings-acct-sheet-general`, the "Folder pane" row of the Mailbox group).
 * One value per account, kept per installation in `localStorage` so that the
 * Settings window writes it and the main window reads it, like the calendar
 * and contact preferences. The default is on; only an explicit off is stored
 * (`"0"`). A `storage` event tells the main window when another window
 * changes the value. Tested in `ui/tests/quotaPref.test.mjs`.
 */

type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** The `localStorage` key that holds the choice for one account. */
export function quotaLineKey(accountId: number): string {
  return `quotaLine:${accountId}`;
}

/** Whether the quota line shows for the account; on when nothing was saved or storage is unavailable. */
export function loadQuotaLine(storage: () => StorageLike, accountId: number): boolean {
  try {
    return storage().getItem(quotaLineKey(accountId)) !== "0";
  } catch {
    return true;
  }
}

/** Saves the choice; on removes the entry (the default), so a removed account leaves at most one stale key behind. */
export function saveQuotaLine(storage: () => StorageLike, accountId: number, on: boolean) {
  try {
    if (on) storage().removeItem(quotaLineKey(accountId));
    else storage().setItem(quotaLineKey(accountId), "0");
  } catch {
    // The choice then lasts until the window closes.
  }
}
