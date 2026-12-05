/**
 * The folder list of the Move to folder dialog (card p2-22): which folders
 * the search text leaves visible and which of them can be chosen.
 */

import type { Mailbox } from "../bridge";
import { mailboxTree, type MailboxNode } from "./format.ts";
import { folderNames } from "./folderNames.ts";

/** Lower case for matching; folder names are compared as people read them. */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

/**
 * The nodes to show for `text`: every folder whose name contains it and the
 * folders above those, so a match keeps its place in the tree. A blank text
 * shows everything. `tree` is a flat depth-first list, as `mailboxTree`
 * gives it.
 */
export function filterTree(tree: MailboxNode[], text: string): MailboxNode[] {
  const needle = fold(text.trim());
  if (needle === "") return tree;
  const keep = new Array<boolean>(tree.length).fill(false);
  tree.forEach((node, i) => {
    if (!folderNames(node.mailbox).some((n) => fold(n).includes(needle))) return;
    keep[i] = true;
    // Walk back to the nearest shallower node, once per depth, to keep the ancestors.
    let depth = node.depth;
    for (let j = i - 1; j >= 0 && depth > 0; j--) {
      const above = tree[j];
      if (above && above.depth < depth) {
        keep[j] = true;
        depth = above.depth;
      }
    }
  });
  return tree.filter((_, i) => keep[i]);
}

/** The id of the first folder in `nodes` that can be chosen, or null. */
export function firstChoosable(nodes: MailboxNode[], disabled: Set<number>): number | null {
  return nodes.find((n) => !disabled.has(n.mailbox.id))?.mailbox.id ?? null;
}

/**
 * The id `by` steps from `current` among the choosable folders of `nodes`,
 * stopping at the ends. With no current choice the first (or, going up, the
 * last) is returned.
 */
export function stepChoice(nodes: MailboxNode[], disabled: Set<number>, current: number | null, by: 1 | -1): number | null {
  const ids = nodes.map((n) => n.mailbox.id).filter((id) => !disabled.has(id));
  if (ids.length === 0) return null;
  const i = current === null ? -1 : ids.indexOf(current);
  if (i === -1) return (by === 1 ? ids[0] : ids[ids.length - 1]) ?? null;
  return ids[Math.min(Math.max(i + by, 0), ids.length - 1)] ?? null;
}

// ---- Go to folder across accounts (card ux-42, slice 7, D88) -----------------

/** Whether a folder's shown name, or the server's name for it (card ux-28), contains the typed text. */
export function folderMatches(m: Pick<Mailbox, "name" | "serverName">, text: string): boolean {
  const needle = fold(text.trim());
  return needle !== "" && folderNames(m).some((n) => fold(n).includes(needle));
}

/** A folder matching the typed text, with the account it is in and the name of its parent (for "in Home"). */
export interface FlatMatch {
  account: number;
  mailbox: Mailbox;
  parent: string | null;
}

/**
 * The folders of every account that match `text`, as one flat list: in the
 * order of the groups given, and inside an account in the tree's order. A
 * blank text matches nothing here (the dialog shows the tree then).
 */
export function flatMatches(
  groups: readonly { account: number; mailboxes: Mailbox[] }[],
  text: string,
): FlatMatch[] {
  const out: FlatMatch[] = [];
  for (const g of groups) {
    for (const node of mailboxTree(g.mailboxes)) {
      if (!folderMatches(node.mailbox, text)) continue;
      const parent = g.mailboxes.find((m) => m.id === node.mailbox.parentId)?.name ?? null;
      out.push({ account: g.account, mailbox: node.mailbox, parent });
    }
  }
  return out;
}

/** The footer of a search in Go to folder: "4 folders in 3 accounts", or just "3 folders" within one account. */
export function matchCountText(folders: number, accounts: number): string {
  const f = `${folders} ${folders === 1 ? "folder" : "folders"}`;
  return accounts > 1 ? `${f} in ${accounts} accounts` : f;
}
