/**
 * Categories (card p4-23, D43): the colour of a category, the names shown
 * for the lower-case names stored on mail, and checks of the master list.
 * The master list is a preference of the device: the desktop keeps it in
 * its settings file, the web client in `localStorage` (see
 * {@link categoryStorage}). See "Categories" in docs/02-architecture.md.
 * Tested in `ui/tests/categories.test.mjs`.
 */
import type { CategoryDef } from "../bridge";

/** Colours of the calendar palette, `--cal-1` to `--cal-8`. */
export const PALETTE_SIZE = 8;

/** The longest category name, in characters (the core's `MAX_NAME_CHARS`). */
export const MAX_NAME_CHARS = 64;

/**
 * The colour token (1 to 8) of a category nobody chose a colour for on this
 * device: FNV-1a of the name's UTF-8 bytes in lower case, as the core's
 * `category::colour_token` computes it, so every device shows the same one.
 */
export function colourToken(name: string): number {
  let hash = 0x811c9dc5;
  for (const b of new TextEncoder().encode(name.trim().toLowerCase())) {
    hash ^= b;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return (hash % PALETTE_SIZE) + 1;
}

/** The key two names share when they are the same category. */
export const keyOf = (name: string) => name.trim().toLowerCase();

/** A category as the UI shows it: its name with the master list's case and its colour token. */
export interface ShownCategory {
  name: string;
  colour: number;
}

/** How a category stored on mail (lower case) is shown: from the master list, else as stored with a derived colour. */
export function shown(name: string, list: readonly CategoryDef[]): ShownCategory {
  const known = list.find((c) => keyOf(c.name) === keyOf(name));
  return known ? { name: known.name, colour: known.colour } : { name, colour: colourToken(name) };
}

/** The categories of a message, in the order of the master list, then the others by name. */
export function shownAll(names: readonly string[] | undefined, list: readonly CategoryDef[]): ShownCategory[] {
  const keys = new Set((names ?? []).map(keyOf));
  const fromList = list.filter((c) => keys.has(keyOf(c.name))).map((c) => ({ name: c.name, colour: c.colour }));
  const listed = new Set(fromList.map((c) => keyOf(c.name)));
  const others = [...keys].filter((k) => !listed.has(k)).sort().map((k) => shown(k, list));
  return [...fromList, ...others];
}

/** The custom properties a dot or chip reads: `--c`, `--c-soft`, `--c-text`. */
export function categoryStyle(colour: number): string {
  const t = colour >= 1 && colour <= PALETTE_SIZE ? colour : 1;
  return `--c: var(--cal-${t}); --c-soft: var(--cal-${t}-soft); --c-text: var(--cal-${t}-text);`;
}

/** Why a name cannot be added to `list` (as `except`'s replacement), or null when it can. */
export function nameProblem(name: string, list: readonly CategoryDef[], except?: string): string | null {
  const n = name.trim();
  if (n === "") return "Enter a name.";
  if ([...n].length > MAX_NAME_CHARS) return `A category name can have at most ${MAX_NAME_CHARS} characters.`;
  const taken = list.some((c) => keyOf(c.name) === keyOf(n) && (except === undefined || keyOf(c.name) !== keyOf(except)));
  return taken ? `There is already a category named “${n}”.` : null;
}

/**
 * Renames a category in the master list. Mail keeps its keyword, which is
 * the lower-case name, so only a change of case is allowed (D43): a new
 * name would leave the messages under the old one.
 */
export function renameProblem(from: string, to: string): string | null {
  return keyOf(from) === keyOf(to) ? null : "Only the capitalization of a category name can be changed.";
}

type StorageLike = Pick<Storage, "getItem" | "setItem">;

const storageKey = (accountId: number) => `categories:${accountId}`;

/** Reads a stored list; anything malformed is left out. */
export function parseList(raw: string | null): CategoryDef[] {
  if (raw === null) return [];
  try {
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return [];
    return value.flatMap((v: unknown) => {
      if (typeof v !== "object" || v === null) return [];
      const { name, colour } = v as { name?: unknown; colour?: unknown };
      return typeof name === "string" && typeof colour === "number" && name.trim() !== ""
        ? [{ name, colour: Math.min(PALETTE_SIZE, Math.max(1, Math.round(colour))) }]
        : [];
    });
  } catch {
    return [];
  }
}

/** The web client's master lists, one per account, in `localStorage`. */
export function categoryStorage(storage: () => StorageLike) {
  return {
    get(accountId: number): CategoryDef[] {
      try {
        return parseList(storage().getItem(storageKey(accountId)));
      } catch {
        return [];
      }
    },
    set(accountId: number, list: CategoryDef[]): void {
      for (const c of list) {
        const problem = nameProblem(c.name, list.filter((o) => o !== c));
        if (problem) throw new Error(problem);
      }
      storage().setItem(storageKey(accountId), JSON.stringify(list.map((c) => ({ name: c.name.trim(), colour: c.colour }))));
    },
  };
}
