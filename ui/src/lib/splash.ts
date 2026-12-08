// The launch splash of `index.html` (card ux-106): drawn by plain markup and
// CSS before any script runs, removed here once the UI has a first view.

/** What the splash needs from the page; a fake in the unit tests. */
export interface SplashHost {
  getElementById(id: string): SplashElement | null;
  reducedMotion(): boolean;
  /** Runs `fn` after `ms` milliseconds. */
  later(fn: () => void, ms: number): void;
}

export interface SplashElement {
  classList: { add(name: string): void };
  remove(): void;
  addEventListener(type: "transitionend", fn: () => void, options?: { once: boolean }): void;
}

/** The CSS fade lasts 150 ms; this is the fallback if no `transitionend` arrives. */
export const SPLASH_FADE_FALLBACK_MS = 300;

/**
 * Fades the splash out and removes it from the page. With reduced motion it
 * is removed at once, with no fade. Safe to call when there is no splash or
 * more than once.
 */
export function removeSplash(host: SplashHost): void {
  const splash = host.getElementById("splash");
  if (!splash) return;
  if (host.reducedMotion()) {
    splash.remove();
    return;
  }
  splash.classList.add("done");
  splash.addEventListener("transitionend", () => splash.remove(), { once: true });
  host.later(() => splash.remove(), SPLASH_FADE_FALLBACK_MS);
}

/** [`removeSplash`] on the real page. */
export function removeSplashNow(): void {
  removeSplash({
    getElementById: (id) => document.getElementById(id),
    reducedMotion: () => window.matchMedia("(prefers-reduced-motion: reduce)").matches,
    later: (fn, ms) => void window.setTimeout(fn, ms),
  });
}
