// The wording of the read-receipt bar (card p4-14). The bar names the
// address the receipt goes to and warns when that is not the sender's
// (RFC 8098 section 2.1): a receipt to another address confirms to that
// address that the message was read.

import type { ReceiptAnswer } from "../bridge/types";

export interface ReceiptNotice {
  text: string;
  /** The receipt would go to an address that is not the sender's. */
  warn: boolean;
}

function list(addresses: string[]): string {
  if (addresses.length <= 1) return addresses.join("");
  return `${addresses.slice(0, -1).join(", ")} and ${addresses[addresses.length - 1]}`;
}

export function receiptNotice(answer: ReceiptAnswer): ReceiptNotice {
  const to = list(answer.to);
  if (answer.elsewhere && to) {
    return {
      text: `This message asks for a read receipt to ${to}, which is not the sender's address.`,
      warn: true,
    };
  }
  const base = "The sender asked to be notified when you read this message.";
  return { text: to ? `${base} The receipt goes to ${to}.` : base, warn: false };
}
