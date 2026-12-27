/** The comments of a document that get a card beside its pages (card ux-142). */
import type { DocxComment } from "amba-office-vue/word";

/** The package makes an element for every card, seen or not (docs/02-architecture.md, "Limits after reading"). */
export const MOST_COMMENTS = 1_000;

type Placed = Pick<DocxComment, "id" | "parent" | "start">;

/** The first `most` in the order of the text, each with its replies after it; the same list when there are no more. */
export function firstComments<C extends Placed>(all: C[], most = MOST_COMMENTS): C[] {
  if (all.length <= most) return all;
  const ids = new Set(all.map((c) => c.id));
  const replies = new Map<string, C[]>();
  const roots: C[] = [];
  for (const c of all) {
    if (!c.parent || !ids.has(c.parent)) roots.push(c);
    else if (replies.has(c.parent)) replies.get(c.parent)!.push(c);
    else replies.set(c.parent, [c]);
  }
  // Those without a place come last, as the package shows them.
  roots.sort((a, b) => (a.start && b.start ? a.start[0] - b.start[0] || a.start[1] - b.start[1] : a.start ? -1 : b.start ? 1 : 0));
  const kept: C[] = [];
  for (const root of roots) {
    for (const c of [root, ...(replies.get(root.id) ?? [])]) {
      if (kept.length === most) return kept;
      kept.push(c);
    }
  }
  return kept;
}
