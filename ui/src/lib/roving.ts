// Roving tab stop for toolbars (ux-03). WebKit on macOS leaves buttons out of
// the Tab order unless the system's full keyboard access is on, so the command
// bar and the module rail were out of reach of Tab. A toolbar is one tab stop;
// the arrow keys, Home and End move between its enabled buttons (the ARIA
// toolbar pattern). See "Keyboard" under Agreed shell in docs/06-design-system.md.

export type Orientation = "horizontal" | "vertical";

/** The index the key moves to among `count` items, or null when the key does not move. */
export function rovingIndex(count: number, current: number, key: string, orientation: Orientation): number | null {
  if (count === 0) return null;
  const back = orientation === "horizontal" ? "ArrowLeft" : "ArrowUp";
  const forward = orientation === "horizontal" ? "ArrowRight" : "ArrowDown";
  const from = current < 0 || current >= count ? 0 : current;
  switch (key) {
    case forward:
      return (from + 1) % count;
    case back:
      return (from - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/**
 * Svelte action: makes the enabled buttons of `node` one tab stop. The stop is
 * the current one (`aria-current="page"`, the open module), else the button
 * last focused, else the first enabled one. Buttons that turn disabled,
 * appear, disappear or are clipped as the window narrows are picked up.
 */
export function rovingToolbar(node: HTMLElement, orientation: Orientation = "horizontal") {
  let dir = orientation;
  let last: HTMLButtonElement | null = null;

  // Commands clipped off the end of the bar are left out: focusing one would
  // scroll the clipped group. They stay on their shortcuts.
  const shown = (b: HTMLElement) => {
    if (b.offsetParent === null) return false;
    const box = b.getBoundingClientRect();
    const outer = (b.parentElement ?? node).getBoundingClientRect();
    return box.right <= outer.right + 1 && box.bottom <= outer.bottom + 1;
  };
  // A toolbar inside another (the rail's account icons, card ux-38) keeps its own buttons.
  node.dataset.roving = "";
  const own = (b: Element) => b.parentElement?.closest("[data-roving]") === node;
  const buttons = () => Array.from(node.querySelectorAll<HTMLButtonElement>("button")).filter(own);
  const items = () => buttons().filter((b) => !b.disabled && shown(b));

  function update() {
    const list = items();
    const current = list.find((b) => b.getAttribute("aria-current") === "page");
    const stop = current ?? (last && list.includes(last) ? last : (list[0] ?? null));
    for (const b of buttons()) {
      const want = b === stop ? "0" : "-1";
      if (b.getAttribute("tabindex") !== want) b.setAttribute("tabindex", want);
    }
  }

  function focusin(e: FocusEvent) {
    if (e.target instanceof HTMLButtonElement && own(e.target)) {
      last = e.target;
      update();
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const list = items();
    const current = list.indexOf(document.activeElement as HTMLButtonElement);
    const next = rovingIndex(list.length, current, e.key, dir);
    if (next === null || current < 0) return;
    // The arrow keys also open the next or previous message (shortcuts.ts);
    // inside a toolbar they only move the focus.
    e.preventDefault();
    e.stopPropagation();
    list[next]?.focus();
  }

  const observer = new MutationObserver(update);
  const resized = new ResizeObserver(update);
  resized.observe(node);
  observer.observe(node, { subtree: true, childList: true, attributes: true, attributeFilter: ["disabled", "hidden", "class", "aria-current"] });
  node.addEventListener("focusin", focusin);
  node.addEventListener("keydown", keydown);
  update();

  return {
    update(next: Orientation = "horizontal") {
      dir = next;
    },
    destroy() {
      observer.disconnect();
      resized.disconnect();
      node.removeEventListener("focusin", focusin);
      node.removeEventListener("keydown", keydown);
      delete node.dataset.roving;
    },
  };
}
