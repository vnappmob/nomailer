import type { ErrorKind } from "./types";

/**
 * An error from the bridge with its kind (card ux-05). `message` is the
 * user-facing text; `kind` is what the UI decides on.
 */
export class BridgeError extends Error {
  readonly kind: ErrorKind;
  /** For an account with two servers: the one that refused (card p5-12). */
  readonly server?: "incoming" | "outgoing";
  /** What the server said about a refused sign-in, as plain text (card p5-12). */
  readonly serverSays?: string;

  constructor(message: string, kind: ErrorKind, detail: { server?: "incoming" | "outgoing"; serverSays?: string } = {}) {
    super(message);
    this.name = "BridgeError";
    this.kind = kind;
    if (detail.server) this.server = detail.server;
    if (detail.serverSays) this.serverSays = detail.serverSays;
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
    const { kind, message, server, serverSays } = e as {
      kind?: unknown;
      message?: unknown;
      server?: unknown;
      serverSays?: unknown;
    };
    if (typeof message === "string") {
      return new BridgeError(message, typeof kind === "string" && KINDS.includes(kind) ? (kind as ErrorKind) : "other", {
        server: server === "incoming" || server === "outgoing" ? server : undefined,
        serverSays: typeof serverSays === "string" && serverSays !== "" ? serverSays : undefined,
      });
    }
  }
  return new Error(typeof e === "string" ? e : String(e));
}
