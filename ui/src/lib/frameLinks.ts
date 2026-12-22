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

/** Takes over the link clicks of a frame's document; does nothing the second time. */
export function guardLinks(doc: Document | null): void {
  if (!doc || !follow || guarded.has(doc)) return;
  guarded.add(doc);
  // A click also stands for Enter on a focused link.
  doc.addEventListener("click", clicked, true);
  doc.addEventListener("auxclick", clicked, true);
}
