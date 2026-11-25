import type { CoreBridge } from "./types";

export type * from "./types";

let bridge: Promise<CoreBridge> | undefined;

/**
 * Returns the bridge of the shell this UI was built for. `$shell` is chosen
 * when the UI is built (see `vite.config.ts`): the desktop bundle contains
 * only the Tauri bridge, the web bundle only the WebAssembly one.
 */
export function getBridge(): Promise<CoreBridge> {
  bridge ??= import("$shell").then((m) => m.bridge);
  return bridge;
}

export { BridgeError, toBridgeError } from "./errors";
