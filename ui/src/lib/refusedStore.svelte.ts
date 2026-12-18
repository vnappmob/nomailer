/**
 * The refused calendar and contacts changes of every account (card ux-87),
 * shared by the module notices, the status bar, the invitation card and the
 * event popover of one window, so a Dismiss in one place removes the line
 * everywhere. The app loads it; nothing here reaches a shell except through
 * the bridge.
 */
import type { CoreBridge, RefusedPimChange } from "../bridge/types";
import { keepIfSame } from "./unchanged";

let items = $state<RefusedPimChange[]>([]);

export const refusedPim = {
  /** Newest first. */
  get items(): RefusedPimChange[] {
    return items;
  },

  /** Reads the lists of these accounts again. */
  async load(bridge: CoreBridge, accountIds: number[]): Promise<void> {
    const lists = await Promise.all(
      accountIds.map((id) => bridge.listRefusedPimChanges(id).catch((): RefusedPimChange[] => [])),
    );
    items = keepIfSame(items, lists.flat().sort((a, b) => b.at - a.at || b.id - a.id));
  },

  /** Dismisses one line wherever it is shown. */
  async dismiss(bridge: CoreBridge, item: RefusedPimChange): Promise<void> {
    try {
      await bridge.dismissRefusedPimChange(item.accountId, item.id);
    } finally {
      // A line already gone from the store (dismissed in another window) goes here too.
      items = items.filter((r) => !(r.id === item.id && r.accountId === item.accountId));
    }
  },

  /** Dismisses several lines (Dismiss all of a module). */
  async dismissAll(bridge: CoreBridge, list: RefusedPimChange[]): Promise<void> {
    for (const item of list) await this.dismiss(bridge, item);
  },
};
