// The print-only document of the window (card p4-20). `PrintView` shows it in
// a sandboxed frame that is invisible on screen and the only thing the page's
// `@media print` rules leave; `printDocument` puts a document there and asks
// the shell for the platform print.

import type { CoreBridge } from "../bridge";

type Listener = (html: string | null) => void;

let current: string | null = null;
let prepared: (() => void) | null = null;
const listeners = new Set<Listener>();

/** The document waiting to be printed, if any. */
export function currentPrintDocument(): string | null {
  return current;
}

export function onPrintDocument(listener: Listener): () => void {
  listeners.add(listener);
  listener(current);
  return () => void listeners.delete(listener);
}

/** `PrintView` calls this once the frame has loaded and has the height of its document. */
export function printFramePrepared(): void {
  prepared?.();
  prepared = null;
}

/** How long to wait for the frame before printing anyway. */
const PREPARE_TIMEOUT_MS = 3000;

/**
 * Prints `html`: shows it in the print frame, waits until the frame is ready,
 * then opens the platform's print dialog. The document stays in the frame
 * afterwards (the dialog is asynchronous on some platforms); the next
 * document replaces it.
 */
export async function printDocument(bridge: Pick<CoreBridge, "printPage">, html: string): Promise<void> {
  const ready = new Promise<void>((resolve) => {
    prepared = resolve;
    setTimeout(resolve, PREPARE_TIMEOUT_MS);
  });
  current = html;
  for (const l of listeners) l(html);
  await ready;
  await bridge.printPage();
}

/** Empties the print frame. */
export function clearPrintDocument(): void {
  current = null;
  for (const l of listeners) l(null);
}
