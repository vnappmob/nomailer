/**
 * Whether the folder pane shows an account's mailbox space under the account
 * name (card ux-70; mockup `settings-acct-sheet-general`, the "Folder pane"
 * row of the Mailbox group). One value per account, kept per installation in
 * `localStorage` so that the Settings window writes it and the main window
 * reads it, like the calendar and contact preferences. The default is off.
 *
 * The folder pane's quota line is not approved yet, so the toggle is hidden
 * (`QUOTA_TOGGLE_SHOWN`) and nothing reads the value yet. When the line ships,
 * set the constant to `true` and let the folder pane call `loadQuotaLine`;
 * a `storage` event tells it when another window changes the value.
 * Tested in `ui/tests/quotaPref.test.mjs`.
 */

/** The Settings toggle is built but stays hidden until the folder pane's quota line ships. */
export const QUOTA_TOGGLE_SHOWN = false;

type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** The `localStorage` key that holds the choice for one account. */
export function quotaLineKey(accountId: number): string {
  return `quotaLine:${accountId}`;
}

/** Whether the quota line shows for the account; off when nothing was saved or storage is unavailable. */
export function loadQuotaLine(storage: () => StorageLike, accountId: number): boolean {
  try {
    return storage().getItem(quotaLineKey(accountId)) === "1";
  } catch {
    return false;
  }
}

/** Saves the choice; off removes the entry, so a removed account leaves at most one stale key behind. */
export function saveQuotaLine(storage: () => StorageLike, accountId: number, on: boolean) {
  try {
    if (on) storage().setItem(quotaLineKey(accountId), "1");
    else storage().removeItem(quotaLineKey(accountId));
  } catch {
    // The choice then lasts until the window closes.
  }
}
