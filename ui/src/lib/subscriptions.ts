/**
 * Accounts without mail and calendar subscriptions (card l-01, D59). The UI
 * branches on the groups an account provides, never on its kind: an account
 * without mail has no rail icon, no place in the Mail module and no mail
 * pages in Settings; one that provides only calendars is listed as a
 * calendar subscription. See "Calendar subscriptions (card l-01, D59)" in
 * the architecture document. Tested in `ui/tests/subscriptions.test.mjs`.
 */

/** The fields these helpers read. */
interface Groups {
  mail?: boolean;
  calendar?: boolean;
  contacts?: boolean;
  /** Set for a CalDAV and CardDAV account (card p5-15), which is never a subscription. */
  dav?: unknown;
}

/** The account provides mail; missing counts as yes (older shells). */
export function hasMail(a: Groups): boolean {
  return a.mail !== false;
}

/** The accounts that provide mail, in order. */
export function mailAccounts<T extends Groups>(accounts: readonly T[]): T[] {
  return accounts.filter(hasMail);
}

/** An account with calendars only, as a calendar subscription is. */
export function calendarOnly(a: Groups): boolean {
  return a.mail === false && a.contacts === false && a.calendar !== false && !a.dav;
}

/** The light palette of `--cal-1` … `--cal-8` in `app.css`. */
export const PALETTE = ["#0f766e", "#4f5bd5", "#b45309", "#be185d", "#6d28d9", "#0369a1", "#4d7c0f", "#57534e"] as const;

function rgb(hex: string): [number, number, number] | null {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m || !m[1]) return null;
  const n = Number.parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** Hue in degrees and saturation (0 to 1) of an RGB colour. */
function hueAndSaturation([r, g, b]: [number, number, number]): [number, number] {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  const l = (max + min) / 510;
  const s = d === 0 ? 0 : d / 255 / (1 - Math.abs(2 * l - 1));
  if (d === 0) return [0, 0];
  const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [(h * 60 + 360) % 360, s];
}

/**
 * The palette colour (1 to 8) nearest to a calendar's own colour, which the
 * subscribe form proposes; null when there is none or it cannot be read. The
 * palette is dark and published colours are often light, so the hue decides;
 * a colour with little saturation is Grey.
 */
export function nearestColour(hex: string | null | undefined): number | null {
  const c = hex ? rgb(hex) : null;
  if (!c) return null;
  const [hue, saturation] = hueAndSaturation(c);
  if (saturation < 0.15) return 8;
  let best = 1;
  let bestDistance = Infinity;
  PALETTE.slice(0, 7).forEach((p, i) => {
    const q = rgb(p);
    if (!q) return;
    const diff = Math.abs(hueAndSaturation(q)[0] - hue);
    const d = Math.min(diff, 360 - diff);
    if (d < bestDistance) {
      bestDistance = d;
      best = i + 1;
    }
  });
  return best;
}

/** "Every hour", "Every 4 hours", "Every 15 minutes", "Every day". */
export function refreshText(minutes: number): string {
  if (minutes >= 24 * 60 && minutes % (24 * 60) === 0) {
    const d = minutes / (24 * 60);
    return d === 1 ? "Every day" : `Every ${d} days`;
  }
  if (minutes >= 60 && minutes % 60 === 0) {
    const h = minutes / 60;
    return h === 1 ? "Every hour" : `Every ${h} hours`;
  }
  return minutes === 1 ? "Every minute" : `Every ${minutes} minutes`;
}

/** "12 events", "1 event", "No events". */
export function eventsText(n: number): string {
  return n === 0 ? "No events" : n === 1 ? "1 event" : `${n.toLocaleString("en")} events`;
}
