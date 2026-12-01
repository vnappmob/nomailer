/**
 * The words of the Unsubscribe confirmation (card ux-59; "Unsubscribe" in
 * docs/06-design-system.md): the dialog names where the action goes and
 * what happens, and the header says afterwards what was done.
 */
import type { Unsubscribe } from "../bridge";

export interface UnsubscribeQuestion {
  title: string;
  text: string;
  /** The body of the message to be sent, shown as it is; none when empty. */
  detail: string | null;
  action: string;
}

/** Whether two domains are the same or one is under the other. */
function related(a: string, b: string): boolean {
  const x = a.toLowerCase();
  const y = b.toLowerCase();
  return x === y || x.endsWith(`.${y}`) || y.endsWith(`.${x}`);
}

/**
 * The confirmation for `offer`. When the action goes to a domain unrelated
 * to the sender's (`senderDomain`), the text says so: the list fields can
 * name any address.
 */
export function unsubscribeQuestion(offer: Unsubscribe, senderDomain: string | null = null): UnsubscribeQuestion {
  const title = `Unsubscribe from ${offer.domain}?`;
  const elsewhere =
    senderDomain && !related(offer.domain, senderDomain) ? ` This is not the sender's domain (${senderDomain.toLowerCase()}).` : "";
  switch (offer.kind) {
    case "oneClick":
      return {
        title,
        text: `NoMailer sends an unsubscribe request to ${offer.domain} now. No cookies or sign-in details are sent with it.${elsewhere}`,
        detail: null,
        action: "Unsubscribe",
      };
    case "mail":
      return {
        title,
        text: `NoMailer sends a message with the subject "${offer.subject ?? "unsubscribe"}" to ${offer.to ?? offer.domain} from this account${offer.body ? ", with the text below" : ""}. It goes through the Outbox like any other message.${elsewhere}`,
        detail: offer.body ? offer.body : null,
        action: "Send message",
      };
    case "page":
      return {
        title,
        text: `The list's unsubscribe page on ${offer.domain} opens in your browser. You may need to confirm there.${elsewhere}`,
        detail: null,
        action: "Open page",
      };
  }
}

/** What the header says once the action is done. */
export function unsubscribeDone(offer: Unsubscribe): string {
  switch (offer.kind) {
    case "oneClick":
      return "Unsubscribe request sent";
    case "mail":
      return "Unsubscribe message queued";
    case "page":
      return "Unsubscribe page opened";
  }
}
