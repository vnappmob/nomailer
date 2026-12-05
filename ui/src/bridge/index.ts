import type { CoreBridge } from "./types";
import { withDisplayNames } from "../lib/folderNames.ts";

export type * from "./types";

let bridge: Promise<CoreBridge> | undefined;

/**
 * Returns the bridge of the shell this UI was built for. `$shell` is chosen
 * when the UI is built (see `vite.config.ts`): the desktop bundle contains
 * only the Tauri bridge, the web bundle only the WebAssembly one.
 */
export function getBridge(): Promise<CoreBridge> {
  bridge ??= import("$shell").then((m) => withShownNames(m.bridge));
  return bridge;
}

export { BridgeError, toBridgeError } from "./errors";

/**
 * The shell's bridge with the folder names of special folders replaced by the
 * names shown for their roles (card ux-28, D87), so every list of folders in
 * the UI agrees. Everything else is the shell's own.
 */
function withShownNames(b: CoreBridge): CoreBridge {
  return Object.assign(Object.create(b) as CoreBridge, {
    listMailboxes: async (accountId: number) => withDisplayNames(await b.listMailboxes(accountId)),
  });
}
