/**
 * The address check of the composer's link dialog (card ux-94, D9x; "Link
 * dialog" under "Composer window" in docs/06-design-system.md). Pure, so it
 * runs under the Node test runner.
 */

/** The address to link to: `https://` added when there is no scheme; null when it is not a web or mail address. */
export function linkAddress(input: string): string | null {
  const value = input.trim();
  if (value === "" || /\s/.test(value)) return null;
  if (/^mailto:[^@\s]+@[^@\s]+$/i.test(value)) return value;
  const withScheme = /^[a-z][a-z0-9+.-]*:/i.test(value) ? value : `https://${value}`;
  if (!/^https?:\/\/[^/\s]+/i.test(withScheme)) return null;
  return withScheme;
}
