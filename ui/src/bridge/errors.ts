import type { ErrorKind } from "./types";

/**
 * An error from the bridge with its kind (card ux-05). `message` is the
 * user-facing text; `kind` is what the UI decides on.
 */
export class BridgeError extends Error {
  readonly kind: ErrorKind;

  constructor(message: string, kind: ErrorKind) {
    super(message);
    this.name = "BridgeError";
    this.kind = kind;
  }
}

const KINDS: readonly string[] = ["auth", "network", "server", "other"];

/**
 * Turns what a shell rejects with into an Error: `{kind, message}` (the
 * desktop shell's and the web core's failures with a kind) becomes a
 * `BridgeError`, a string an `Error`.
 */
export function toBridgeError(e: unknown): Error {
  if (e instanceof Error) return e;
  if (typeof e === "object" && e !== null) {
    const { kind, message } = e as { kind?: unknown; message?: unknown };
    if (typeof message === "string") {
      return new BridgeError(message, typeof kind === "string" && KINDS.includes(kind) ? (kind as ErrorKind) : "other");
    }
  }
  return new Error(typeof e === "string" ? e : String(e));
}
