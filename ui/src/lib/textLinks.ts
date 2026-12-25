/**
 * Links in a plain-text message (card ux-140, D118). The core finds the
 * addresses and the UI shows them as elements of the page, not of a frame, so
 * the page hears the pointer itself: this action reports the hovered or
 * focused link to the same chip as a frame's (`linkHover.ts`) and gives a
 * click to the same follower (`frameLinks.ts`). The window itself never
 * navigates, whatever the shell.
 *
 * Selecting and copying stay as they are for text without links: a drag that
 * selects text does not open the link it ends on, and what is copied holds no
 * link. The links are therefore not `a` elements: a drag that starts inside an
 * `a` selects nothing in WebKit, even when it is not draggable.
 */
import { followLink } from "./frameLinks.ts";
import type { HoveredLink } from "./linkHover.ts";

type Report = (link: HoveredLink | null) => void;

/** Marks the links of `TextParts.svelte`. */
const LINK = "[data-text-link]";

/** Where each link goes; kept out of the markup, so nothing copied can hold it. */
const targets = new WeakMap<Element, string>();

/** Svelte action on one link: the address it opens. */
export function linkTarget(node: HTMLElement, href: string) {
  targets.set(node, href);
  return {
    update(next: string) {
      targets.set(node, next);
    },
  };
}

/** What a click on a link does: `follow`, or nothing because it ended a selection. */
export function clickOpens(event: { type: string; button: number; detail: number }, selecting: boolean): boolean {
  // Of the other buttons only the middle one opens a link.
  if (event.type === "auxclick") return event.button === 1;
  // `detail` is 0 for a click made by assistive technology; a second click is
  // the first one's double click.
  return event.detail === 0 || (event.detail === 1 && !selecting);
}

function linkAt(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>(LINK) : null;
}

/** Svelte action on the element that holds the text; `report` gets the link to show, or null. */
export function textLinks(node: HTMLElement, report: Report) {
  let shown: HTMLElement | null = null;

  const show = (link: HTMLElement | null) => {
    if (link === shown) return;
    shown = link;
    if (!link) return report(null);
    const { left, top, right, bottom } = link.getBoundingClientRect();
    report({ href: targets.get(link) ?? "", rect: { left, top, right, bottom } });
  };
  const over = (e: Event) => show(linkAt(e.target) ?? linkAt(document.activeElement));
  const left = () => show(node.contains(document.activeElement) ? linkAt(document.activeElement) : null);
  const focused = (e: Event) => show(linkAt(e.target));

  const clicked = (e: MouseEvent) => {
    const link = linkAt(e.target);
    if (!link) return;
    e.preventDefault();
    const selection = window.getSelection();
    if (clickOpens(e, !!selection && !selection.isCollapsed)) followLink(targets.get(link) ?? "");
  };

  // A real link answers Enter with a click; this one has to be told.
  const pressed = (e: KeyboardEvent) => {
    const link = linkAt(e.target);
    if (!link || e.key !== "Enter" || e.repeat || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    e.stopPropagation();
    followLink(targets.get(link) ?? "");
  };

  const copied = (e: ClipboardEvent) => {
    const selection = window.getSelection();
    if (e.defaultPrevented || !e.clipboardData || !selection || selection.rangeCount === 0 || selection.isCollapsed) return;
    if (![...node.querySelectorAll(LINK)].some((link) => selection.containsNode(link, true))) return;
    const html = document.createElement("span");
    html.style.whiteSpace = "pre-wrap";
    html.append(selection.getRangeAt(0).cloneContents());
    for (const link of html.querySelectorAll(LINK)) link.replaceWith(...link.childNodes);
    e.clipboardData.setData("text/plain", selection.toString());
    e.clipboardData.setData("text/html", html.outerHTML);
    e.preventDefault();
  };

  // The text was rendered again (the setting changed): a link that is gone
  // sends no `mouseout`.
  const changes = new MutationObserver(() => {
    if (shown && !shown.isConnected) show(null);
  });
  changes.observe(node, { childList: true });
  node.addEventListener("mouseover", over);
  node.addEventListener("mouseleave", left);
  node.addEventListener("focusin", focused);
  node.addEventListener("focusout", left);
  node.addEventListener("click", clicked);
  node.addEventListener("auxclick", clicked);
  node.addEventListener("keydown", pressed);
  document.addEventListener("copy", copied);
  return {
    update(next: Report) {
      report = next;
    },
    destroy() {
      changes.disconnect();
      document.removeEventListener("copy", copied);
      show(null);
    },
  };
}
