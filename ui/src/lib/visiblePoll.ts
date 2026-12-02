// A poll that runs only while the window is visible (card p2-35, D79).
//
// The outbox poll reads the local store every few seconds to show what the
// queue sent or refused. Nobody sees that while the window is hidden or
// minimized, so the poll stops then and reads once at once when the window
// shows again. Nothing it reads is lost meanwhile: the queue and the store
// keep running in the shell.

/** The part of `document` the poll needs. */
export interface PageVisibility {
  readonly hidden: boolean;
  addEventListener(type: "visibilitychange", listener: () => void): void;
  removeEventListener(type: "visibilitychange", listener: () => void): void;
}

/** The timer functions the poll needs; tests pass their own. */
export interface PollTimers {
  setInterval(run: () => void, ms: number): unknown;
  clearInterval(id: unknown): void;
}

const browserTimers: PollTimers = {
  setInterval: (run, ms) => setInterval(run, ms),
  clearInterval: (id) => clearInterval(id as ReturnType<typeof setInterval>),
};

/**
 * Runs `run` every `ms` milliseconds while `page` is visible; when the page
 * shows again after being hidden, runs it at once and then on the interval.
 * Returns a function that stops the poll for good.
 */
export function visiblePoll(
  run: () => void,
  ms: number,
  page: PageVisibility,
  timers: PollTimers = browserTimers,
): () => void {
  let timer: unknown = null;
  const start = () => {
    if (timer === null) timer = timers.setInterval(run, ms);
  };
  const pause = () => {
    if (timer === null) return;
    timers.clearInterval(timer);
    timer = null;
  };
  const changed = () => {
    if (page.hidden) {
      pause();
    } else if (timer === null) {
      run();
      start();
    }
  };
  if (!page.hidden) start();
  page.addEventListener("visibilitychange", changed);
  return () => {
    page.removeEventListener("visibilitychange", changed);
    pause();
  };
}
