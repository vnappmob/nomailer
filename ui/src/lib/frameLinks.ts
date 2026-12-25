/**
 * Clicks on links of a message frame (card ux-102).
 *
 * WebView2 refuses a frame's navigation under the app's content security
 * policy before the shell is asked, and shows its "This content is blocked"
 * page in place of the message. Chromium runs the listeners the page adds to
 * a sandboxed frame without scripts, so the click is cancelled here, in the
 * frame, and the address goes to the shell's navigation policy. WebKit does
 * not run these listeners (card ux-101): there the webview asks the shell
 * about the navigation itself, as before.
 */

type Follow = (href: string) => void;

let follow: Follow | null = null;
const guarded = new WeakSet<Document>();

/** Who takes a clicked address, once per window; null leaves links to the webview. */
export function setLinkFollower(next: Follow | null): void {
  follow = next;
}

/** Hands a clicked address of a text message to the window's follower (card ux-140); without one nothing opens. */
export function followLink(href: string): void {
  follow?.(href);
}

function clicked(event: Event): void {
  const mouse = event as MouseEvent;
  // Of the other buttons only the middle one opens a link.
  if (mouse.type === "auxclick" && mouse.button !== 1) return;
  const link = (mouse.target as Element | null)?.closest?.("a[href], area[href]");
  const href = link?.getAttribute("href");
  if (href === null || href === undefined || !follow) return;
  mouse.preventDefault();
  // As written in the document: a relative address must not be resolved
  // against the app's own.
  follow(href);
}

/** Takes over the link clicks of a frame's document, once; false when it cannot. */
export function guardLinks(doc: Document | null): boolean {
  if (!doc || !follow) return false;
  if (guarded.has(doc)) return true;
  guarded.add(doc);
  // A click also stands for Enter on a focused link.
  doc.addEventListener("click", clicked, true);
  doc.addEventListener("auxclick", clicked, true);
  return true;
}

/** How often, and for how long, a frame is looked at for its new document. */
const LOOK_MS = 16;
const LOOK_FOR_MS = 10_000;

/**
 * Takes over the link clicks of every document `frame` shows; returns what
 * stops it. A new `srcdoc` replaces the document a moment later without an
 * event the page hears (`load` waits for the message's pictures), so the frame
 * is looked at until the new document is there, and no longer.
 */
export function guardFrame(frame: HTMLIFrameElement): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const expect = (before: Document | null) => {
    clearTimeout(timer);
    if (!follow) return;
    const until = performance.now() + LOOK_FOR_MS;
    const look = () => {
      const doc = frame.contentDocument;
      if (doc !== before && doc?.URL === "about:srcdoc" && guardLinks(doc)) return;
      if (performance.now() < until) timer = setTimeout(look, LOOK_MS);
    };
    look();
  };
  const guard = () => void guardLinks(frame.contentDocument);
  const changes = new MutationObserver(() => expect(frame.contentDocument));
  changes.observe(frame, { attributes: true, attributeFilter: ["srcdoc"] });
  frame.addEventListener("load", guard);
  frame.addEventListener("mouseenter", guard);
  expect(null);
  return () => {
    clearTimeout(timer);
    changes.disconnect();
    frame.removeEventListener("load", guard);
    frame.removeEventListener("mouseenter", guard);
  };
}
