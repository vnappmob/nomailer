import type { CoreBridge } from "../bridge";

/**
 * The `sandbox` of the frames that show a message body: the reader, the
 * conversation and the message of a selection (D36, D37, D119).
 *
 * `allow-same-origin` lets the pane read the document's height. It must never
 * hold `allow-scripts`: with both, a message's script could leave the sandbox.
 *
 * In the desktop app on macOS a click on an email address is a navigation of
 * the frame, which WebKit refuses before it asks the shell unless the frame
 * may open other schemes than web addresses. The shell still decides each
 * one: it takes only a clicked email address and refuses the rest.
 */
export function messageSandbox(bridge: Pick<CoreBridge, "framesOpenMailAddresses">): string {
  return bridge.framesOpenMailAddresses ? "allow-same-origin allow-top-navigation-to-custom-protocols" : "allow-same-origin";
}
