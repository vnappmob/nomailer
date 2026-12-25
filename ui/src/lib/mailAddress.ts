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
/** The message a pane showed last, for a click whose event arrives after the pane has moved on. */
let gone: number | null = null;

/**
 * Notes that a pane shows this message; the returned function takes it back.
 * A conversation is registered by the reader around it, with the row that
 * stands for it.
 */
export function showMessage(emailId: number | null | undefined): () => void {
  if (emailId === null || emailId === undefined) return () => {};
  const key = Symbol();
  shown.set(key, emailId);
  return () => {
    shown.delete(key);
    gone = emailId;
  };
}

/**
 * What a click in this window was in: a stored message, or an opened file,
 * whose viewer covers the pane below it. When no pane shows a message any
 * more, it is the one shown last, since a click can only have been in a
 * message that was on screen. Null only while the window has shown none, so
 * never for a click in one. The messages of a conversation share an account,
 * so any of them will do.
 */
export function shownMessage(): number | "file" | null {
  const ids = [...shown.values()];
  const id = ids.includes(0) ? 0 : (ids[ids.length - 1] ?? gone);
  return id === 0 ? "file" : id;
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
