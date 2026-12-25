/**
 * An email address clicked in a message opens New message (card ux-141,
 * D119). The shell, or the web client's bridge, tells the window the
 * address; the window writes from the account of the message it shows. A
 * click in a frame does not say which message it was in, so the panes
 * register what they show. The address is untrusted: it goes to the core as
 * it is, which reads its fields.
 */

/** Messages the panes of this window show now, by local id; 0 for an opened message file. */
const shown = new Map<symbol, number>();

/** Notes that a pane shows this message; the returned function takes it back. */
export function showMessage(emailId: number | null | undefined): () => void {
  if (emailId === null || emailId === undefined) return () => {};
  const key = Symbol();
  shown.set(key, emailId);
  return () => void shown.delete(key);
}

/**
 * The stored message a click in this window was in, or null for an opened
 * file, whose viewer covers the pane below it, and when nothing is shown. The
 * messages of a conversation share an account, so any of them will do.
 */
export function shownMessage(): number | null {
  const ids = [...shown.values()];
  return ids.includes(0) ? null : (ids[ids.length - 1] ?? null);
}

/** A second click on the same address within this time is the first one's double click. */
const AGAIN_MS = 1000;

/** Calls `write` for a clicked address: once for a double click, and not while the same address is being opened. */
export function addressClicks(write: (address: string) => Promise<void>, now: () => number = () => performance.now()): (address: string) => void {
  let last: { address: string; at: number; busy: boolean } | null = null;
  return (address) => {
    if (last?.address === address && (last.busy || now() - last.at < AGAIN_MS)) return;
    const click = { address, at: now(), busy: true };
    last = click;
    void write(address).finally(() => (click.busy = false));
  };
}
