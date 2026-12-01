// When the app asks for a new version (card rel-06): at start-up, then once
// the last attempt is an hour old, noticed by a one-minute tick (so a laptop
// that slept is covered), and whenever the window regains focus. A failed
// check is tried once more after a minute. Never two checks at once.

export const CHECK_EVERY_MS = 60 * 60 * 1000;
export const RETRY_AFTER_MS = 60 * 1000;
export const TICK_MS = 60 * 1000;

export interface Scheduler {
  /** Checks now (start-up). */
  start(): Promise<void>;
  /** Focus regained: checks if the last attempt is older than an hour. */
  nudge(): Promise<void>;
  stop(): void;
}

export interface SchedulerDeps {
  /** Resolves true when the check succeeded, false when it failed. */
  check: () => Promise<boolean>;
  now: () => number;
  setTimer: (fn: () => void, ms: number) => unknown;
  clearTimer: (handle: unknown) => void;
}

export function createScheduler(deps: SchedulerDeps): Scheduler {
  let last: number | null = null;
  let running = false;
  let retried = false;
  let tick: unknown;
  let retry: unknown;
  let stopped = false;

  async function run(): Promise<void> {
    if (running || stopped) return;
    running = true;
    last = deps.now();
    let ok = false;
    try {
      ok = await deps.check();
    } catch {
      ok = false;
    } finally {
      running = false;
    }
    if (stopped) return;
    if (ok) {
      retried = false;
    } else if (!retried) {
      retried = true;
      retry = deps.setTimer(() => void run(), RETRY_AFTER_MS);
    } else {
      retried = false;
    }
  }

  async function nudge(): Promise<void> {
    if (last === null || deps.now() - last >= CHECK_EVERY_MS) await run();
  }

  return {
    async start() {
      tick = deps.setTimer(function again() {
        void nudge();
        tick = deps.setTimer(again, TICK_MS);
      }, TICK_MS);
      await run();
    },
    nudge,
    stop() {
      stopped = true;
      deps.clearTimer(tick);
      deps.clearTimer(retry);
    },
  };
}
