/**
 * Small pure helpers of the message window (card p4-20); see "Message window"
 * in docs/06-design-system.md.
 */

/** The message a window was opened for (`?window=message&email=7`), or null. */
export function emailIdFromSearch(search: string): number | null {
  const raw = new URLSearchParams(search).get("email");
  if (raw === null || !/^[0-9]{1,15}$/.test(raw)) return null;
  const id = Number(raw);
  return id > 0 ? id : null;
}

/** The title of the window: the subject, or "(no subject)". */
export function messageWindowTitle(subject: string | null): string {
  const trimmed = subject?.trim() ?? "";
  return trimmed === "" ? "(no subject)" : trimmed;
}
