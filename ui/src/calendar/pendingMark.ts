/**
 * The quiet pending mark (card ux-116). A change waiting for the queue marks
 * its event only once it has waited this long, so a good connection, which
 * confirms in well under a second, shows nothing, while an offline or slow
 * server still does.
 */
export const PENDING_MARK_AFTER_MS = 2000;

/**
 * Remembers since when each event has been pending. One instance serves a
 * whole grid: `update` is called when the occurrences change and when the one
 * timer it asks for fires, and the grid redraws only when the answer changes.
 */
export class PendingMarks {
  private since = new Map<string, number>();

  /**
   * @param keys the events that are pending now
   * @param now the current time in milliseconds
   * @returns the keys to mark (sorted, so equal answers compare equal) and how
   *   long until the next event reaches the threshold, or null when none waits
   */
  update(keys: readonly string[], now: number): { shown: string[]; nextIn: number | null } {
    const next = new Map<string, number>();
    const shown: string[] = [];
    let nextIn: number | null = null;
    for (const key of keys) {
      const from = this.since.get(key) ?? now;
      next.set(key, from);
      const wait = from + PENDING_MARK_AFTER_MS - now;
      if (wait <= 0) shown.push(key);
      else nextIn = nextIn === null ? wait : Math.min(nextIn, wait);
    }
    this.since = next;
    return { shown: shown.sort(), nextIn };
  }
}
