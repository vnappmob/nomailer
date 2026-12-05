/**
 * Runs an async task for a burst of signals at most twice: once at the first
 * signal and once more after it finished when more signals came meanwhile
 * (card p2-37: a queue run that changes many messages announces each change).
 */
export function coalesce(task: () => Promise<void>): () => void {
  let running = false;
  let again = false;
  const run = (): void => {
    if (running) {
      again = true;
      return;
    }
    running = true;
    void task()
      .catch(() => {})
      .finally(() => {
        running = false;
        if (again) {
          again = false;
          run();
        }
      });
  };
  return run;
}
