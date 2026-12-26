/** The questions to the shell as the three views ask them, and the words for what fails. */
import { shell } from "$office";
import type { Opened } from "./shell/types";

export { shell };
export type { Format, Opened } from "./shell/types";

/** Why a read failed: `kind` is what the package's editors look at, `code` what this window words. */
export interface Failure {
  kind: "conflict" | "busy" | "refused" | "invalid" | "failed";
  code: string;
  message: string;
  currentVersion?: string;
}

export const isFailure = (e: unknown): e is Failure => typeof e === "object" && e !== null && "code" in e && "kind" in e;

function failure(e: unknown): Failure {
  if (isFailure(e)) return e;
  if (typeof e === "string") {
    try {
      const read: unknown = JSON.parse(e);
      if (isFailure(read)) return read;
    } catch {
      // Not one of the reader's.
    }
  }
  return { kind: "failed", code: "internal", message: String(e) };
}

/** Failures that mean nothing more of this file can be read. */
const ENDED = new Set(["memory", "reader_stopped", "timeout", "not_open"]);
let onEnded: (why: Failure) => void = () => {};
/** Called when the reader is gone while the file is shown. */
export const watchReader = (cb: typeof onEnded) => (onEnded = cb);

export const open = (): Promise<Opened> =>
  shell.open().catch((e: unknown) => {
    throw failure(e);
  });

export function read<T>(method: string, args?: Record<string, unknown>): Promise<T> {
  return (shell.read(method, args) as Promise<T>).catch((e: unknown) => {
    const why = failure(e);
    if (ENDED.has(why.code)) onEnded(why);
    throw why;
  });
}

/** What stands where one page or block of cells could not be drawn; the rest stays readable. */
export const partText = () => "This part could not be shown.";

/** Any call that would change the file. The reader has none, so nothing is even sent. */
const refuse = () => Promise.reject({ kind: "refused", code: "view_only", message: "This window only shows the file." } satisfies Failure);

/** `reads`, and a refusal for every other call the editors' ports know. */
export function readsOnly<T extends object>(reads: Partial<T>, writes: readonly (keyof T)[]): T {
  return { ...Object.fromEntries(writes.map((name) => [name, refuse])), ...reads } as T;
}

/** Marks the first content for the measurements: after it was painted. */
let marked = false;
export function contentRead() {
  if (marked) return;
  marked = true;
  requestAnimationFrame(() => requestAnimationFrame(() => performance.mark("office-content")));
}
