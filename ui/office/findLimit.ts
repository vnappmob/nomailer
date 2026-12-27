/**
 * Find in a document or a presentation looks for a limited number of matches (card ux-142), as it
 * does in a workbook. The packages look for every one and mark each on the page with an element of
 * its own; one letter in a long text on one page is enough to keep the window busy for a minute.
 */

/** Matches that are looked for (docs/02-architecture.md, "Limits after reading"). */
export const MOST_HITS = 5_000;

/**
 * Runs a search of the packages, which go from match to match with `String.prototype.indexOf`:
 * after `most` of them there is no further one. `more`: there was.
 */
export function limited<T>(most: number, search: () => T): { found: T; more: boolean } {
  const plain = String.prototype.indexOf;
  let left = most;
  let more = false;
  String.prototype.indexOf = function (what, from) {
    const at = plain.call(this, what, from);
    if (at < 0 || left-- > 0) return at;
    more = true;
    return -1;
  };
  try {
    return { found: search(), more };
  } finally {
    String.prototype.indexOf = plain;
  }
}
