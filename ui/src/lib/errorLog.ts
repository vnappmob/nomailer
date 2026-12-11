/**
 * Uncaught errors of a window reach the shell's log (card p2-41, "P2: logs
 * and problem reports" in docs/02-architecture.md). One line per error:
 * kind, message and the first few stack frames reduced to `file:line:col`.
 * Nothing else of the page is read. The shell redacts and cuts the line
 * again; this module keeps it short and keeps a loop from flooding the log.
 */

/** Longest line sent, in characters (the log itself cuts at 400). */
export const MAX_LINE = 380;
const MAX_MESSAGE = 200;
const MAX_FRAMES = 4;
export const MAX_PER_WINDOW = 20;
export const WINDOW_MS = 60_000;

/** `name:line:col` of the end of a stack frame, with the path and query dropped. */
function frameOf(raw: string): string | null {
  const m = /([^/\\\s()@?#]+)(?:\?[^:\s)]*)?:(\d+)(?::(\d+))?\)?\s*$/.exec(raw.trim());
  if (!m) return null;
  return m[3] ? `${m[1]}:${m[2]}:${m[3]}` : `${m[1]}:${m[2]}`;
}

export function frames(stack: string | undefined, max = MAX_FRAMES): string[] {
  if (!stack) return [];
  const out: string[] = [];
  for (const raw of stack.split("\n")) {
    const f = frameOf(raw);
    if (f) out.push(f);
    if (out.length >= max) break;
  }
  return out;
}

function describe(value: unknown): { text: string; stack?: string } {
  if (value instanceof Error) {
    return { text: `${value.name}: ${value.message}`, stack: value.stack };
  }
  if (typeof value === "string") return { text: value };
  return { text: "non-error value" };
}

/** `error: TypeError: x is undefined @ main.js:1:2 < app.js:3:4`. */
export function formatLine(
  kind: "error" | "unhandledrejection",
  value: unknown,
  where?: { file?: string; line?: number; col?: number },
): string {
  const { text, stack } = describe(value);
  let at = frames(stack);
  if (at.length === 0 && where?.file) {
    const file = frameOf(`${where.file}:${where.line ?? 0}:${where.col ?? 0}`);
    if (file) at = [file];
  }
  const message = text.replace(/\s+/g, " ").trim().slice(0, MAX_MESSAGE);
  const line = `${kind}: ${message}${at.length ? ` @ ${at.join(" < ")}` : ""}`;
  return line.slice(0, MAX_LINE);
}

/** At most `max` lines per `windowMs`; the rest are counted, not sent. */
export function createLimiter(max = MAX_PER_WINDOW, windowMs = WINDOW_MS) {
  let start = -Infinity;
  let sent = 0;
  let suppressed = 0;
  return {
    /** True when the line may be sent. */
    take(now: number): boolean {
      if (now - start >= windowMs) {
        start = now;
        sent = 0;
      }
      if (sent < max) {
        sent += 1;
        return true;
      }
      suppressed += 1;
      return false;
    },
    /** Lines dropped since the last call; resets the count. */
    flush(): number {
      const n = suppressed;
      suppressed = 0;
      return n;
    },
  };
}

const IGNORED = /^ResizeObserver loop/;

/**
 * Listens for `error` and `unhandledrejection` on `win` and passes each line
 * to `send`. A failure of `send` is swallowed, so reporting never raises
 * another error. Returns a function that stops listening.
 */
export function installErrorLog(
  win: Pick<Window, "addEventListener" | "removeEventListener">,
  send: (line: string) => void,
  now: () => number = () => Date.now(),
  timers: Pick<typeof globalThis, "setTimeout"> = globalThis,
): () => void {
  const limiter = createLimiter();
  let timer = false;
  const emit = (line: string) => {
    try {
      send(line);
    } catch {
      // Reporting must not raise a second error.
    }
  };
  const handle = (line: string) => {
    if (limiter.take(now())) {
      emit(line);
      return;
    }
    if (!timer) {
      timer = true;
      timers.setTimeout(() => {
        timer = false;
        const n = limiter.flush();
        if (n > 0) emit(`suppressed ${n} further errors`);
      }, WINDOW_MS);
    }
  };
  const onError = (e: Event) => {
    const ev = e as ErrorEvent;
    if (IGNORED.test(ev.message ?? "")) return;
    handle(
      formatLine("error", ev.error ?? ev.message ?? "", {
        file: ev.filename,
        line: ev.lineno,
        col: ev.colno,
      }),
    );
  };
  const onRejection = (e: Event) => {
    handle(formatLine("unhandledrejection", (e as PromiseRejectionEvent).reason));
  };
  win.addEventListener("error", onError);
  win.addEventListener("unhandledrejection", onRejection);
  return () => {
    win.removeEventListener("error", onError);
    win.removeEventListener("unhandledrejection", onRejection);
  };
}
