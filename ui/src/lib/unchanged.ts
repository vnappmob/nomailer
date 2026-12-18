// Polls that read the same data again must not look like a change (card perf-09).
//
// A timer that reads the local store every minute and assigns the answer to
// state makes every part of the page that reads it run again, even when
// nothing differs: a new array is a new value to the framework. The page
// then does the work of a change (diffing, measuring, layout) at a time when
// nobody has changed anything. These helpers keep the old value when the
// new one holds the same data.

/** True when both hold the same data (compared as JSON, so plain data only). */
export function sameData(a: unknown, b: unknown): boolean {
  return a === b || JSON.stringify(a) === JSON.stringify(b);
}

/** `next` when it differs from `current`, otherwise `current`, so a state that is assigned the result does not change. */
export function keepIfSame<T>(current: T, next: T): T {
  return sameData(current, next) ? current : next;
}
