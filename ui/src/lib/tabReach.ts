// Keyboard reach for buttons (ux-03). WebKit on macOS, in Safari and in the
// desktop app's webview, leaves buttons and links out of the Tab order unless
// the system's full keyboard access is on, which most people never turn on.
// So Tab skipped the Settings pages, dialogs and the reading pane. Every
// button and link that does not choose its own `tabindex` gets
// `tabindex="0"`; components that want a button out of the Tab order (quick
// actions, roving toolbars, the alphabet index) already set `tabindex="-1"`,
// and those choices are kept. See "Keyboard" in docs/06-design-system.md.

//
// Content an editor owns (`contenteditable`, the composer and the signature
// editor) is left alone: a link there is text, and ProseMirror redraws a node
// whose attributes change behind its back, which made this observer and the
// editor add and redraw the link forever (the page hung on any link in a
// draft or signature; card p2-sig-01).

const SELECTOR = "button:not([tabindex]), a[href]:not([tabindex])";

/** Gives the untabbable buttons and links in `root` (and `root` itself) a tab stop. */
export function reachButtons(root: ParentNode & Node): number {
  let changed = 0;
  const mark = (el: Element) => {
    if (el.closest("[contenteditable]:not([contenteditable='false'])")) return;
    el.setAttribute("tabindex", "0");
    changed += 1;
  };
  if (root instanceof Element && root.matches(SELECTOR)) mark(root);
  for (const el of root.querySelectorAll(SELECTOR)) mark(el);
  return changed;
}

/** Keeps every button and link added under `root` reachable with Tab. Returns a stop function. */
export function watchTabReach(root: ParentNode & Node): () => void {
  reachButtons(root);
  const observer = new MutationObserver((records) => {
    for (const r of records) {
      for (const n of r.addedNodes) if (n instanceof Element) reachButtons(n);
      // A component dropped its own tabindex: the button needs one again.
      if (r.type === "attributes" && r.target instanceof Element) reachButtons(r.target);
    }
  });
  observer.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ["tabindex"] });
  return () => observer.disconnect();
}
