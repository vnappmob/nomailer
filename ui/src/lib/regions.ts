// F6 and Shift+F6 move the focus between the regions of the Mail module, as
// in Outlook (ux-06; "Keyboard" in docs/06-design-system.md): the folder
// pane, the message list, the reading pane and the command bar, wrapping
// round and skipping regions that are not shown.

/** A region: its element, and where the focus lands inside it. */
export interface Region {
  element: HTMLElement | null;
  /** The region's own tab stop; when absent or nothing matches, the region itself takes the focus. */
  stop?: string;
  /** False when the region is not shown (a closed flyout, the hidden pane of the one-pane layout). */
  shown: boolean;
}

/**
 * The index of the region to go to from `current` (-1 when the focus is in
 * none): the next shown one, or with `back` the previous, wrapping round.
 * -1 when no region is shown.
 */
export function nextRegion(shown: boolean[], current: number, back: boolean): number {
  const n = shown.length;
  if (!shown.some(Boolean)) return -1;
  let i = current < 0 ? (back ? n : -1) : current;
  for (let k = 0; k < n; k++) {
    i = (i + (back ? -1 : 1) + n) % n;
    if (shown[i]) return i;
  }
  return -1;
}

/** Whether the key event is F6 (forward) or Shift+F6 (back); null for any other key. */
export function regionKey(e: Pick<KeyboardEvent, "key" | "shiftKey" | "altKey" | "metaKey" | "ctrlKey">): "forward" | "back" | null {
  if (e.key !== "F6" || e.altKey || e.metaKey || e.ctrlKey) return null;
  return e.shiftKey ? "back" : "forward";
}

/** The element of a region that takes the focus. */
export function regionTarget(region: Region): HTMLElement | null {
  const el = region.element;
  if (!el) return null;
  if (region.stop) {
    for (const candidate of el.querySelectorAll<HTMLElement>(region.stop)) {
      if (candidate.getClientRects().length > 0) return candidate;
    }
  }
  if (!el.hasAttribute("tabindex")) el.setAttribute("tabindex", "-1");
  return el;
}

/** Moves the focus to the next or previous region; true when it moved. */
export function cycleRegions(regions: Region[], active: Element | null, back: boolean): boolean {
  const shown = regions.map((r) => r.shown && r.element !== null && r.element.getClientRects().length > 0);
  const current = active ? regions.findIndex((r) => r.element?.contains(active) ?? false) : -1;
  const to = nextRegion(shown, current, back);
  const target = to < 0 ? null : regionTarget(regions[to]!);
  if (!target) return false;
  target.focus();
  return true;
}
