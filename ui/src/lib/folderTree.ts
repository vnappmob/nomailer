/**
 * Collapsing and expanding folders that have subfolders (card ux-69): the
 * folder pane and the Move to folder dialog share one device-local state.
 * It is a preference of this device, never sent to the server.
 */

import type { Mailbox } from "../bridge";
import { mailboxTree, type MailboxNode } from "./format.ts";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The `localStorage` key of the open folders. */
export const FOLDER_TREE_KEY = "nomailer.folderTree";

/** Which folders the user opened (true) or closed (false); a folder without an entry is closed. */
export type OpenFolders = Readonly<Record<number, boolean>>;

export function loadOpenFolders(storage: () => StorageLike): OpenFolders {
  try {
    const raw = storage().getItem(FOLDER_TREE_KEY);
    if (raw === null) return {};
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return {};
    const out: Record<number, boolean> = {};
    for (const [k, v] of Object.entries(parsed)) {
      const id = Number(k);
      if (Number.isSafeInteger(id) && typeof v === "boolean") out[id] = v;
    }
    return out;
  } catch {
    return {};
  }
}

export function saveOpenFolders(storage: () => StorageLike, open: OpenFolders) {
  try {
    storage().setItem(FOLDER_TREE_KEY, JSON.stringify(open));
  } catch {
    // The choice then lasts until the app closes.
  }
}

export function isOpen(open: OpenFolders, id: number): boolean {
  return open[id] === true;
}

export function setOpen(open: OpenFolders, id: number, value: boolean): OpenFolders {
  return open[id] === value ? open : { ...open, [id]: value };
}

/** A folder of the flat tree, with what the pane needs to draw its arrow. */
export interface TreeRow extends MailboxNode {
  hasChildren: boolean;
  open: boolean;
}

/**
 * The rows to show: the flat depth-first `tree` of `mailboxTree` without the
 * folders under a closed folder. With `all` every folder is shown (a search
 * in Move to folder), and the arrows then show them open.
 */
export function visibleRows(tree: readonly MailboxNode[], open: OpenFolders, all = false): TreeRow[] {
  const out: TreeRow[] = [];
  // Depth of the closed folder whose subtree is being skipped, or null.
  let skipBelow: number | null = null;
  tree.forEach((node, i) => {
    if (skipBelow !== null) {
      if (node.depth > skipBelow) return;
      skipBelow = null;
    }
    const hasChildren = (tree[i + 1]?.depth ?? 0) > node.depth;
    const isOpened = all || isOpen(open, node.mailbox.id);
    out.push({ ...node, hasChildren, open: hasChildren && isOpened });
    if (hasChildren && !isOpened) skipBelow = node.depth;
  });
  return out;
}

/** The ids of the folders under `id`, at any depth. */
export function descendantIds(mailboxes: readonly Mailbox[], id: number): Set<number> {
  const out = new Set<number>();
  const queue = [id];
  while (queue.length > 0) {
    const at = queue.pop();
    for (const m of mailboxes) {
      if (m.parentId === at && !out.has(m.id)) {
        out.add(m.id);
        queue.push(m.id);
      }
    }
  }
  return out;
}

/** The ids of the folders above `id`, nearest first. */
export function ancestorIds(mailboxes: readonly Mailbox[], id: number): number[] {
  const out: number[] = [];
  let at = mailboxes.find((m) => m.id === id)?.parentId ?? null;
  while (at !== null && !out.includes(at)) {
    out.push(at);
    at = mailboxes.find((m) => m.id === at)?.parentId ?? null;
  }
  return out;
}

/** `open` with every folder above `id` opened, so a folder chosen from a search or a notice is visible. */
export function revealFolder(open: OpenFolders, mailboxes: readonly Mailbox[], id: number): OpenFolders {
  let next = open;
  for (const a of ancestorIds(mailboxes, id)) next = setOpen(next, a, true);
  return next;
}

/**
 * The unread count of a closed folder: its own and that of every folder
 * under it. Drafts count their total, not unread mail, so they keep their
 * own number.
 */
export function combinedUnread(mailboxes: readonly Mailbox[], id: number): number {
  const own = mailboxes.find((m) => m.id === id);
  if (!own) return 0;
  if (own.role === "drafts") return own.unread ?? 0;
  let sum = own.unread ?? 0;
  for (const d of descendantIds(mailboxes, id)) {
    const m = mailboxes.find((x) => x.id === d);
    if (m && m.role !== "drafts") sum += m.unread ?? 0;
  }
  return sum;
}

/** What the arrow keys do on a focused folder: open it, close it, or move the focus. */
export type TreeKey =
  | { do: "open" }
  | { do: "close" }
  | { do: "focus"; id: number };

/**
 * Right opens a closed folder and otherwise goes to its first subfolder;
 * Left closes an open folder and otherwise goes to its parent, as Outlook
 * does. `rows` are the shown rows of one tree.
 */
export function treeKey(rows: readonly TreeRow[], mailboxes: readonly Mailbox[], id: number, key: "ArrowLeft" | "ArrowRight"): TreeKey | null {
  const i = rows.findIndex((r) => r.mailbox.id === id);
  const row = rows[i];
  if (!row) return null;
  if (key === "ArrowRight") {
    if (!row.hasChildren) return null;
    if (!row.open) return { do: "open" };
    const child = rows[i + 1];
    return child ? { do: "focus", id: child.mailbox.id } : null;
  }
  if (row.open) return { do: "close" };
  const parent = mailboxes.find((m) => m.id === row.mailbox.parentId);
  return parent && rows.some((r) => r.mailbox.id === parent.id) ? { do: "focus", id: parent.id } : null;
}

/**
 * The folders that have subfolders in the subtree of `root`, `root` itself
 * included, or in the whole account when `root` is null (card ux-124).
 */
export function parentIds(mailboxes: readonly Mailbox[], root: number | null): number[] {
  const inside = root === null ? null : descendantIds(mailboxes, root);
  if (inside !== null && root !== null) inside.add(root);
  const parents = new Set<number>();
  for (const m of mailboxes) {
    if (m.parentId !== null && (inside === null || inside.has(m.parentId))) parents.add(m.parentId);
  }
  return mailboxes.filter((m) => parents.has(m.id)).map((m) => m.id);
}

/**
 * `open` with every folder that has subfolders in the subtree of `root`
 * (the whole account when null) opened or closed: Expand all and Collapse
 * all of the account and folder menus (card ux-124).
 */
export function setSubtreeOpen(open: OpenFolders, mailboxes: readonly Mailbox[], root: number | null, value: boolean): OpenFolders {
  let next = open;
  for (const id of parentIds(mailboxes, root)) next = setOpen(next, id, value);
  return next;
}

/** Whether {@link setSubtreeOpen} would change anything; the menu item is dimmed otherwise (D88). */
export function subtreeWouldChange(open: OpenFolders, mailboxes: readonly Mailbox[], root: number | null, value: boolean): boolean {
  return parentIds(mailboxes, root).some((id) => isOpen(open, id) !== value);
}

/**
 * The folder to select after the subtree of `root` (the whole account when
 * null) is collapsed while `current` is shown: the outermost collapsed folder
 * above `current`, which is then the visible row, or null when `current`
 * stays visible (as closing one folder does, card ux-69).
 */
export function selectionAfterCollapse(mailboxes: readonly Mailbox[], root: number | null, current: number | null): number | null {
  if (current === null || !mailboxes.some((m) => m.id === current)) return null;
  const above = ancestorIds(mailboxes, current);
  if (root === null) return above.length > 0 ? (above[above.length - 1] ?? null) : null;
  return above.includes(root) ? root : null;
}

/**
 * The folder an account header opens (card ux-124): the Inbox, or for an
 * account without one (a mailbox another user shares) its first folder in
 * the pane's order; null when it has no folders.
 */
export function headerFolder(mailboxes: readonly Mailbox[]): number | null {
  const inbox = mailboxes.find((m) => m.role === "inbox");
  if (inbox) return inbox.id;
  return mailboxTree([...mailboxes])[0]?.mailbox.id ?? null;
}
