/** The words about a nearly full or full mailbox (card p4-15). */
import type { Quota } from "../bridge";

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
