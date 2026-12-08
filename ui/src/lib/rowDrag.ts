/**
 * A plain drag of a message row onto a folder, tracked from pointer events.
 *
 * Also used to reorder accounts (rail, folder pane, Settings; `reorderAt`).
 *
 * Why not HTML5 drag and drop: in the desktop app the shell registers its own
 * drag-and-drop handler on every window (it opens `.eml` files dropped from
 * the Finder), and on macOS that handler takes every drop in the window, so a
 * `drop` event never reaches the page; the folder rows saw no `dragover`.
 * Pointer events are not affected, work the same in a browser, and leave the
 * native drag (Option held, the message as files, `drag_out.rs`) to the
 * platform.
 */

/** Pixels the pointer must move before a press becomes a drag. */
export const DRAG_THRESHOLD = 5;

export interface RowDragHooks<T = number> {
  /** The text of the ghost that follows the pointer. */
  label: () => string;
  /** The drag began (the pointer moved past the threshold). */
  begin: () => void;
  /** The target under the pointer, or null. Called when it changes. */
  over: (target: T | null) => void;
  /** The button was released; `target` is the target under the pointer, if any. */
  drop: (target: T | null) => void;
  /**
   * The element that is being dragged, when the ghost should be a copy of it (an account row in
   * Settings) instead of a text label. The copy keeps its size and follows the pointer.
   */
  ghostOf?: () => HTMLElement | null;
  /** Finds the target at a point; the default finds a folder row (`data-folder`). */
  at?: (doc: Document, x: number, y: number) => T | null;
  /** The drag ended, dropped or not. */
  end: () => void;
  /**
   * Press and drag to select (card ux-109): when set, a press whose first
   * move past the threshold is mostly vertical is not a drag. Tracking stops
   * without `begin` or `end`, and this takes over from that move.
   */
  vertical?: (move: PointerEvent | MouseEvent) => void;
}

/** The folder row under a point, by its `data-folder` attribute. */
export function folderAt(doc: Document, x: number, y: number): number | null {
  const el = doc.elementFromPoint(x, y)?.closest<HTMLElement>("[data-folder]");
  if (!el) return null;
  const id = Number(el.dataset.folder);
  return Number.isFinite(id) ? id : null;
}

/** Where a dragged account would land: before the account `before`, or at the end when null. */
export interface ReorderTarget {
  before: number | null;
}

/**
 * The place a dragged item would take in a list of rows marked
 * `data-reorder="<id>"` inside the element marked `data-reorder-group="<group>"`
 * (an element with `data-reorder-end` stands for the end of the list). The
 * pointer in the lower half of a row means after it. Null when the point is not
 * over the group's rows.
 */
export function reorderAt(
  doc: Document,
  group: string,
  ids: readonly number[],
  x: number,
  y: number,
): ReorderTarget | null {
  const el = doc.elementFromPoint(x, y)?.closest<HTMLElement>(`[data-reorder-group="${group}"] [data-reorder], [data-reorder-group="${group}"][data-reorder]`);
  if (!el) return null;
  if (el.hasAttribute("data-reorder-end")) return { before: null };
  const id = Number(el.dataset.reorder);
  const i = ids.indexOf(id);
  if (i < 0) return null;
  const box = el.getBoundingClientRect();
  return { before: y > box.top + box.height / 2 ? (ids[i + 1] ?? null) : id };
}

/** Whether the press may start a row drag: the main button, no Option or Alt (native drag), no Ctrl (context menu on macOS). */
export function startsRowDrag(e: PointerEvent | MouseEvent): boolean {
  return e.button === 0 && !e.altKey && !e.ctrlKey;
}

/**
 * Follows the pointer from a press. Nothing happens until the pointer has
 * moved {@link DRAG_THRESHOLD} pixels, so a click stays a click. Escape
 * cancels. After a drag the click that follows the release is swallowed.
 */
export function trackRowDrag<T = number>(
  press: PointerEvent | MouseEvent,
  hooks: RowDragHooks<T>,
  doc: Document = document,
): void {
  const find = (x: number, y: number): T | null => (hooks.at ? hooks.at(doc, x, y) : (folderAt(doc, x, y) as T | null));
  const startX = press.clientX;
  const startY = press.clientY;
  let dragging = false;
  let ghost: HTMLElement | null = null;
  let folder: T | null = null;

  // A copy of the dragged element keeps its place relative to the pointer; the label sits beside it.
  let copyOf: DOMRect | null = null;
  const place = (x: number, y: number) => {
    if (!ghost) return;
    ghost.style.transform = copyOf ? `translate(${x - startX}px, ${y - startY}px)` : `translate(${x + 14}px, ${y + 10}px)`;
  };

  const move = (e: MouseEvent) => {
    if (!dragging) {
      const dx = e.clientX - startX;
      const dy = e.clientY - startY;
      if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
      if (hooks.vertical && Math.abs(dy) > Math.abs(dx)) {
        finish(false);
        hooks.vertical(e);
        return;
      }
      dragging = true;
      const source = hooks.ghostOf?.() ?? null;
      if (source) {
        copyOf = source.getBoundingClientRect();
        ghost = source.cloneNode(true) as HTMLElement;
        ghost.removeAttribute("id");
        ghost.className = "drag-ghost row-ghost";
        ghost.style.left = `${copyOf.left}px`;
        ghost.style.top = `${copyOf.top}px`;
        ghost.style.width = `${copyOf.width}px`;
        ghost.style.height = `${copyOf.height}px`;
        // A copy of a row must not answer to a test or a script as the row itself.
        for (const el of [ghost, ...Array.from(ghost.querySelectorAll("*"))]) {
          for (const a of Array.from(el.attributes)) if (a.name.startsWith("data-")) el.removeAttribute(a.name);
        }
        for (const el of ghost.querySelectorAll("[tabindex], button")) el.setAttribute("tabindex", "-1");
      } else {
        ghost = doc.createElement("div");
        ghost.className = "drag-ghost";
        ghost.textContent = hooks.label();
      }
      ghost.setAttribute("aria-hidden", "true");
      doc.body.append(ghost);
      hooks.begin();
    }
    e.preventDefault();
    place(e.clientX, e.clientY);
    const now = find(e.clientX, e.clientY);
    if (now !== folder) {
      folder = now;
      hooks.over(now);
    }
  };

  const finish = (dropped: boolean, e?: MouseEvent) => {
    doc.removeEventListener("pointermove", move, true);
    doc.removeEventListener("pointerup", up, true);
    doc.removeEventListener("pointercancel", cancel, true);
    doc.removeEventListener("keydown", key, true);
    if (!dragging) return;
    ghost?.remove();
    // The release ends in a click on a common ancestor of the press and the release;
    // it must not select a row.
    const swallow = (c: Event) => {
      c.stopPropagation();
      c.preventDefault();
    };
    doc.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => doc.removeEventListener("click", swallow, true), 0);
    const target = dropped && e ? find(e.clientX, e.clientY) : null;
    if (dropped) hooks.drop(target);
    hooks.end();
  };

  const up = (e: MouseEvent) => finish(true, e);
  const cancel = () => finish(false);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape" && dragging) {
      e.preventDefault();
      e.stopPropagation();
      finish(false);
    }
  };

  doc.addEventListener("pointermove", move, true);
  doc.addEventListener("pointerup", up, true);
  doc.addEventListener("pointercancel", cancel, true);
  doc.addEventListener("keydown", key, true);
}
