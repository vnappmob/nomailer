/**
 * Running a search as the user types (card perf-12, D111): at once, one at a
 * time, and only for the newest text. Requests made while one runs replace
 * each other, so fast typing never queues work behind it.
 */
export interface Latest<T> {
  /** Runs `value` now, or after the running one if nothing newer replaces it. */
  request(value: T): void;
  /** Forgets the waiting request. The running one finishes. */
  drop(): void;
  /** Resolves when nothing runs or waits. */
  idle(): Promise<void>;
}

export function latestOnly<T>(run: (value: T) => Promise<void>): Latest<T> {
  let waiting: { value: T } | null = null;
  let running: Promise<void> | null = null;

  async function drain() {
    while (waiting !== null) {
      const { value } = waiting;
      waiting = null;
      try {
        await run(value);
      } catch {
        // `run` reports its own failures; a later request must still run.
      }
    }
    running = null;
  }

  return {
    request(value) {
      waiting = { value };
      running ??= drain();
    },
    drop() {
      waiting = null;
    },
    idle: () => running ?? Promise.resolve(),
  };
}
