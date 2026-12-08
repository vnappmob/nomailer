/**
 * The look of selected rows in the message list (card ux-109, option C of
 * the design): contiguous selected rows form one block, rounded only at its
 * first and last row, with the list's hairline in `--line-selected` between
 * them. A day header ends a block. The hairline above an unselected row that
 * follows a block is hidden.
 */
import type { Item } from "./listLayout";

export interface RunEdge {
  /** The row above is not selected (or is a header): the block's top corners are rounded. */
  start: boolean;
  /** The row below is not selected (or is a header): the block's bottom corners are rounded. */
  end: boolean;
}

/**
 * Where the selected row at `i` of the laid-out items sits in its block; null
 * when it is not a selected row. Only the neighbours in the layout count,
 * so headers split blocks.
 */
export function runEdge<R>(items: readonly Item<R>[], i: number, selected: (row: R) => boolean): RunEdge | null {
  const it = items[i];
  if (!it || it.kind !== "row" || !selected(it.row)) return null;
  const sel = (j: number) => {
    const n = items[j];
    return n !== undefined && n.kind === "row" && selected(n.row);
  };
  return { start: !sel(i - 1), end: !sel(i + 1) };
}

/** The row at `i` is unselected and follows a selected row: its hairline is hidden. */
export function followsSelected<R>(items: readonly Item<R>[], i: number, selected: (row: R) => boolean): boolean {
  const it = items[i];
  const prev = items[i - 1];
  return it?.kind === "row" && !selected(it.row) && prev?.kind === "row" && selected(prev.row);
}
