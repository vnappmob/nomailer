import type { Box, Recipient } from "./recipients.ts";

/**
 * What the recipient fields of one composer let each other do (card ux-95):
 * a chip is dragged from one field to another, and the menu moves it. The
 * fields of a composer share a `group` (its id prefix) and each is a `box`.
 */
export interface FieldHandle {
  list(): Recipient[];
  set(next: Recipient[]): void;
  /** Shows or hides the insertion bar of a chip being dragged over the field. */
  hot(index: number | null): void;
}

const fields = new Map<string, FieldHandle>();
const key = (group: string, box: Box) => `${group}:${box}`;

/** Registers a field; returns the function that removes it. */
export function registerField(group: string, box: Box, handle: FieldHandle): () => void {
  const k = key(group, box);
  fields.set(k, handle);
  return () => {
    if (fields.get(k) === handle) fields.delete(k);
  };
}

export function fieldOf(group: string, box: Box): FieldHandle | undefined {
  return fields.get(key(group, box));
}

/** The box of the group's field under the point, if any. */
export function boxAt(group: string, x: number, y: number): { box: Box; el: HTMLElement } | null {
  for (const el of document.elementsFromPoint(x, y)) {
    if (!(el instanceof HTMLElement)) continue;
    const hit = el.closest<HTMLElement>("[data-rcpt-box]");
    if (hit && hit.dataset.rcptGroup === group) return { box: hit.dataset.rcptBox as Box, el: hit };
  }
  return null;
}

/** The position in the field's list where a chip dropped at the point would go. */
export function dropIndex(el: HTMLElement, x: number, y: number): number {
  const chips = [...el.querySelectorAll<HTMLElement>("[data-chip]")];
  for (let i = 0; i < chips.length; i++) {
    const r = chips[i]?.getBoundingClientRect();
    if (!r) continue;
    if (y < r.top) return i;
    if (y <= r.bottom && x < r.left + r.width / 2) return i;
  }
  return chips.length;
}
