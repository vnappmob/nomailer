/** The words about a nearly full or full mailbox (card p4-15). */
import type { Quota, QuotaUnlimited } from "../bridge";

/** What to tell the user at this level; null while there is room. */
export function quotaAdvice(quota: Pick<Quota, "level">): string | null {
  if (quota.level === "full") {
    return "The mailbox is full. New mail may be refused and messages cannot be sent. Empty Deleted Items or delete large messages.";
  }
  if (quota.level === "near") {
    return "The mailbox is almost full. Empty Deleted Items or delete large messages to make room.";
  }
  return null;
}

/**
 * How the folder pane's mailbox space line looks (card ux-71, mockup
 * `mail-quota`): normal, orange above 80 percent used, red above 99. The
 * ratio is read from the bytes, since `Quota.percent` is rounded down.
 */
export type QuotaTone = "ok" | "warn" | "over";

export const QUOTA_WARN_ABOVE = 80;
export const QUOTA_OVER_ABOVE = 99;

export function quotaTone(quota: Pick<Quota, "used" | "limit">): QuotaTone {
  if (!(quota.limit > 0)) return "ok";
  const ratio = (quota.used / quota.limit) * 100;
  if (ratio > QUOTA_OVER_ABOVE) return "over";
  if (ratio > QUOTA_WARN_ABOVE) return "warn";
  return "ok";
}

/** The line stays visible when its account section is collapsed once it is orange or red. */
export function quotaStaysVisible(quota: Pick<Quota, "used" | "limit">): boolean {
  return quotaTone(quota) !== "ok";
}

/** The tooltip, also shown on keyboard focus: "74% used · 6.9 GB of 9.3 GB". */
export function quotaTooltip(quota: Quota, size: (bytes: number) => string): string {
  return `${quota.percent}% used · ${size(quota.used)} of ${size(quota.limit)}`;
}

/** The accessible name: the warning is spoken, so it does not rest on colour alone. */
export function quotaAccessibleName(quota: Quota, size: (bytes: number) => string): string {
  const tone = quotaTone(quota);
  const warning = tone === "over" ? ", full" : tone === "warn" ? ", almost full" : "";
  return `Mailbox space: ${quotaTooltip(quota, size)}${warning}. Opens account details.`;
}

/** Whether the server set a limit (card p5-11): false for `{ unlimited: true }`, which is no usage to show. */
export function isLimited(quota: Quota | QuotaUnlimited): quota is Quota {
  return "percent" in quota;
}

/** What Settings says for the stored quota; `undefined` quota means the server does not report one. */
export function quotaStatusText(quota: Quota | QuotaUnlimited | undefined): string {
  if (quota && !isLimited(quota)) return "No limit set on the server";
  return "Not reported by the server";
}

/** Help under the disabled "Show mailbox space" switch when there is no meter to show. */
export function quotaLineHelp(quota: Quota | QuotaUnlimited | undefined): string | null {
  if (quota === undefined) return "The server does not report mailbox space.";
  return isLimited(quota) ? null : "This mailbox has no limit on the server.";
}
