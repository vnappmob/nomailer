/**
 * Which calendars are shown, per installation (`localStorage`, keys
 * `calendarHidden` and `calendarShown`, by account id); the server's
 * `isVisible` is the default. Shared by the Calendar module and the
 * calendar inside Mail (card ux-118).
 */

export type ByAccount = Record<string, number[]>;

export const HIDDEN_KEY = "calendarHidden";
export const SHOWN_KEY = "calendarShown";

type Store = Pick<Storage, "getItem">;

/** One stored map; anything missing or malformed reads as empty. */
export function readByAccount(storage: () => Store, key: string): ByAccount {
  try {
    const v = JSON.parse(storage().getItem(key) ?? "{}") as unknown;
    return v && typeof v === "object" && !Array.isArray(v) ? (v as ByAccount) : {};
  } catch {
    return {};
  }
}

/** Whether a calendar of `accountId` is shown. */
export function calendarShown(
  hidden: ByAccount,
  shown: ByAccount,
  accountId: number | undefined,
  c: { id: number; isVisible: boolean },
): boolean {
  const key = String(accountId);
  if (hidden[key]?.includes(c.id)) return false;
  if (shown[key]?.includes(c.id)) return true;
  return c.isVisible;
}
