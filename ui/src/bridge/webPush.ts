import type { ErrorKind, SyncErrorEvent } from "./types";

/**
 * The page's side of push in the web client (architecture document, "P4:
 * push in the web client"): the core reads the event stream; the page tells
 * it whether the tab is visible and turns its sync events into the bridge's
 * shape. Kept apart from `web.ts` so it can be tested without WebAssembly.
 */

/** The part of `document` this module uses. */
export interface VisibilitySource {
  readonly visibilityState: string;
  addEventListener(type: "visibilitychange", listener: () => void): void;
  removeEventListener(type: "visibilitychange", listener: () => void): void;
}

/**
 * Reports the page's visibility now and on every change. A page that is
 * `hidden` is not visible; every other state (`visible`, and `prerender` in
 * older browsers) counts as visible. Returns a function that stops.
 */
export function followVisibility(doc: VisibilitySource, set: (visible: boolean) => void): () => void {
  const report = () => set(doc.visibilityState !== "hidden");
  report();
  doc.addEventListener("visibilitychange", report);
  return () => doc.removeEventListener("visibilitychange", report);
}

const KINDS: readonly ErrorKind[] = ["auth", "network", "server", "other"];

/** The core's `{accountId, error}` JSON text as a `SyncErrorEvent`, or null when it is not one. */
export function parseSyncError(text: string): SyncErrorEvent | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const { accountId, error } = value as { accountId?: unknown; error?: unknown };
  if (typeof accountId !== "number") return null;
  if (error === null) return { accountId, error: null };
  if (typeof error !== "object") return null;
  const { kind, message } = error as { kind?: unknown; message?: unknown };
  if (typeof message !== "string") return null;
  const known = KINDS.find((k) => k === kind) ?? "other";
  return { accountId, error: { kind: known, message } };
}
