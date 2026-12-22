/**
 * Which link of a message frame is under the pointer or focused (card
 * ux-101, D97), for the hover chip.
 *
 * The frame is sandboxed without scripts, and WebKit does not run listeners
 * the page adds to its document, but `allow-same-origin` lets the page read
 * that document, including the `:hover` state and the focused element
 * (checked in a real WKWebView, `apps/desktop/tests/shell.rs`). One timer
 * for every frame of the window reads it.
 *
 * The timer runs only while a frame can have a hovered or focused link
 * (card perf-02); before, a window with a message open woke several times a
 * second for nothing. The page hears no event from inside a frame, and in a
 * real WKWebView not even `mouseenter` on the frame element (checked in
 * `apps/desktop/tests/shell.rs`), but its own `mousemove`, `mouseover` and
 * `mouseout` show the pointer moving in the window, and a frame's `:hover`
 * shows that the pointer is over it. So:
 * - the pointer moving in the page, the focus moving, or a frame appearing
 *   starts the timer;
 * - it keeps running while the pointer is over a frame, or a frame holds the
 *   focus of a focused page: every `PERIOD_MS` for `ACTIVE_MS` after the
 *   last movement seen (in the page, or of the element hovered in a frame),
 *   then every `RESTING_MS`;
 * - otherwise, and while the page is hidden, it stops, after one last read
 *   that clears the chip.
 *
 * The action also takes over the frame's link clicks where the webview needs
 * it (card ux-102, `frameLinks.ts`).
 */

import { guardFrame } from "./frameLinks.ts";

/** The link a frame reports: its `href` as written, and where it is in the window. */
export interface HoveredLink {
  href: string;
  rect: { left: number; top: number; right: number; bottom: number };
}

type Report = (link: HoveredLink | null) => void;
type Listener = () => void;

/** The part of a frame element the watcher uses; tests pass their own. */
export interface FrameLike {
  matches(selector: string): boolean;
}

type PageEvent = "focusin" | "focusout" | "visibilitychange" | "mousemove" | "mouseover" | "mouseout";

/** The page around the frames: its focus, its visibility and its focus events. */
export interface PageLike {
  readonly activeElement: unknown;
  readonly visibilityState: string;
  hasFocus(): boolean;
  addEventListener(type: PageEvent, listener: Listener, options?: { capture?: boolean; passive?: boolean }): void;
  removeEventListener(type: PageEvent, listener: Listener, options?: { capture?: boolean }): void;
}

/** The window's focus events: the focus moving into a frame blurs the window. */
export interface WindowLike {
  addEventListener(type: "blur" | "focus", listener: Listener): void;
  removeEventListener(type: "blur" | "focus", listener: Listener): void;
}

/** The timer functions and clock the watcher needs; tests pass their own. */
export interface Timers {
  setTimeout(run: () => void, ms: number): unknown;
  clearTimeout(id: unknown): void;
  now(): number;
}

export const PERIOD_MS = 150;
export const ACTIVE_MS = 10_000;
export const RESTING_MS = 1_000;

/** The link of `frame` that is hovered, or focused while the frame has the focus. */
export function linkIn(frame: HTMLIFrameElement): HoveredLink | null {
  let doc: Document | null = null;
  try {
    doc = frame.contentDocument;
  } catch {
    return null;
  }
  if (!doc) return null;
  let link: Element | null = null;
  if (frame.matches(":hover")) link = doc.querySelector("a[href]:hover, area[href]:hover");
  if (!link && document.activeElement === frame) link = doc.activeElement?.closest("a[href], area[href]") ?? null;
  if (!link) return null;
  const href = link.getAttribute("href") ?? "";
  const box = frame.getBoundingClientRect();
  const r = link.getBoundingClientRect();
  return {
    href,
    rect: { left: box.left + r.left, top: box.top + r.top, right: box.left + r.right, bottom: box.top + r.bottom },
  };
}

/** The innermost element of `frame` under the pointer, which changes as the pointer moves over it. */
export function hoveredIn(frame: HTMLIFrameElement): unknown {
  try {
    const all = frame.contentDocument?.querySelectorAll(":hover");
    return all && all.length > 0 ? all[all.length - 1] : null;
  } catch {
    return null;
  }
}

/**
 * A watcher over the frames of one window. `read` gives a frame's link and
 * `hovered` the element under the pointer in it; the page, the window and
 * the timers are the browser's in the app and fakes in tests.
 */
export function createLinkHover<F extends FrameLike>(
  read: (frame: F) => HoveredLink | null,
  hovered: (frame: F) => unknown,
  page: PageLike,
  win: WindowLike,
  timers: Timers,
) {
  interface Watch {
    report: Report;
    last: string | null;
    under: unknown;
  }
  const frames = new Map<F, Watch>();
  let timer: unknown = null;
  /** When the pointer or the focus was last seen moving. */
  let moved = timers.now();

  const check = (frame: F, watch: Watch) => {
    const link = read(frame);
    const key = link ? `${link.href}\n${Math.round(link.rect.left)},${Math.round(link.rect.top)}` : null;
    const under = frame.matches(":hover") ? hovered(frame) : null;
    if (under !== watch.under) {
      watch.under = under;
      if (under !== null) moved = timers.now();
    }
    if (key === watch.last) return;
    watch.last = key;
    watch.report(link);
  };

  /** How long until the next read, or null when nothing can change unseen. */
  const next = (): number | null => {
    if (page.visibilityState === "hidden") return null;
    let live = false;
    for (const [frame] of frames) {
      if (frame.matches(":hover") || (page.activeElement === frame && page.hasFocus())) live = true;
    }
    if (!live) return null;
    return timers.now() - moved < ACTIVE_MS ? PERIOD_MS : RESTING_MS;
  };

  const readAll = () => {
    if (page.visibilityState === "hidden") return;
    for (const [frame, watch] of frames) check(frame, watch);
  };

  const schedule = (ms: number | null) => {
    if (timer !== null) timers.clearTimeout(timer);
    timer = ms === null ? null : timers.setTimeout(tick, ms);
    period = ms;
  };
  let period: number | null = null;

  function tick() {
    timer = null;
    readAll();
    schedule(next());
  }

  /**
   * The pointer moved in the page or the focus moved: it may be on its way
   * into a frame, which the page will not hear, so the timer runs for one
   * period at least; the reads then decide whether it goes on.
   */
  const stirred = () => {
    moved = timers.now();
    if (frames.size === 0 || page.visibilityState === "hidden") return;
    if (timer === null || period !== PERIOD_MS) schedule(PERIOD_MS);
  };

  // The focus moves into a frame after the window's `blur`, so the page's
  // active element is read a moment later.
  const focusMoved = () => void timers.setTimeout(stirred, 0);
  const pointerEvents = ["mousemove", "mouseover", "mouseout"] as const;
  let listening = false;
  const listen = (on: boolean) => {
    if (on === listening) return;
    listening = on;
    if (on) {
      for (const t of pointerEvents) page.addEventListener(t, stirred, { capture: true, passive: true });
      page.addEventListener("focusin", focusMoved);
      page.addEventListener("focusout", focusMoved);
      page.addEventListener("visibilitychange", focusMoved);
      win.addEventListener("blur", focusMoved);
      win.addEventListener("focus", focusMoved);
    } else {
      for (const t of pointerEvents) page.removeEventListener(t, stirred, { capture: true });
      page.removeEventListener("focusin", focusMoved);
      page.removeEventListener("focusout", focusMoved);
      page.removeEventListener("visibilitychange", focusMoved);
      win.removeEventListener("blur", focusMoved);
      win.removeEventListener("focus", focusMoved);
    }
  };

  return {
    /** Starts watching `frame`; returns the calls of a Svelte action. */
    watch(frame: F, report: Report) {
      const watch: Watch = { report, last: null, under: null };
      frames.set(frame, watch);
      listen(true);
      stirred();
      return {
        update(next: Report) {
          watch.report = next;
        },
        destroy() {
          frames.delete(frame);
          if (watch.last) watch.report(null);
          if (frames.size === 0) {
            listen(false);
            schedule(null);
          }
        },
      };
    },
    /** The current wait between reads, or null when the timer is stopped; for tests. */
    get period(): number | null {
      return timer === null ? null : period;
    },
  };
}

let shared: ReturnType<typeof createLinkHover<HTMLIFrameElement>> | null = null;

/** Svelte action: calls `report` when the hovered or focused link of the frame changes, with null when there is none. */
export function linkHover(frame: HTMLIFrameElement, report: Report) {
  shared ??= createLinkHover<HTMLIFrameElement>(linkIn, hoveredIn, document, window, {
    setTimeout: (run, ms) => setTimeout(run, ms),
    clearTimeout: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
    now: () => performance.now(),
  });
  const watch = shared.watch(frame, report);
  const unguard = guardFrame(frame);
  return {
    update: watch.update,
    destroy() {
      unguard();
      watch.destroy();
    },
  };
}
