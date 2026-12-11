/**
 * Report a problem to the support contact (card ux-127, D104): the choices
 * of the dialog. The message itself is built by the core
 * (`nomailer_core::support`); see "P2: report a problem to the support
 * contact" in docs/02-architecture.md.
 */
import type { ProblemChoice } from "../bridge/types";

/** What the Support contact field says under an address it refuses. */
export const SUPPORT_ADDRESS_HINT = "Enter an email address, for example support@example.test.";

/**
 * One email address: `local@domain` with a dot inside the domain, nothing
 * else. The same rule as the core's `support::is_address`.
 */
export function isSupportAddress(address: string): boolean {
  const a = address.trim();
  const at = a.indexOf("@");
  if (at <= 0 || a.indexOf("@", at + 1) !== -1) return false;
  if (/[\s<>,;"]/.test(a) || /\p{Cc}/u.test(a)) return false;
  const domain = a.slice(at + 1);
  const dot = domain.indexOf(".");
  return dot > 0 && !domain.endsWith(".") && !domain.includes("..");
}

const STORAGE_KEY = "nomailer.supportContact";

/** The web client's support contact, kept in the page's local storage. */
export function readSupportContact(): string {
  try {
    return globalThis.localStorage?.getItem(STORAGE_KEY) ?? "";
  } catch {
    return "";
  }
}

export function writeSupportContact(address: string): void {
  try {
    if (address === "") globalThis.localStorage?.removeItem(STORAGE_KEY);
    else globalThis.localStorage?.setItem(STORAGE_KEY, address);
  } catch {
    // A browser that refuses storage keeps no contact; Save to file still works.
  }
}

/** The account fields the dialog uses. */
export interface ReportAccount {
  id: number;
  name: string;
  username: string;
  sendingOff?: boolean;
  parentId?: number | null;
  mail?: boolean;
}

/** The accounts From lists: the user's own accounts with mail. */
export function senders<A extends ReportAccount>(accounts: readonly A[]): A[] {
  return accounts.filter((a) => a.mail !== false && (a.parentId ?? null) === null);
}

/** "Work (minh.tran@example.test)", or the address alone when it is the name. */
export function fromLabel(a: ReportAccount): string {
  return a.name.trim() === "" || a.name === a.username ? a.username : `${a.name} (${a.username})`;
}

/** An account cannot send while it must sign in again or its organization turned sending off. */
export function canSend(a: ReportAccount, signIn: readonly number[]): boolean {
  return !a.sendingOff && !signIn.includes(a.id);
}

/**
 * The account From starts with: the selected one if it can send, else the
 * first that can, else the selected one (Send is then disabled).
 */
export function defaultFrom(list: readonly ReportAccount[], signIn: readonly number[], selected: number | null): number | null {
  const chosen = list.find((a) => a.id === selected);
  if (chosen && canSend(chosen, signIn)) return chosen.id;
  return list.find((a) => canSend(a, signIn))?.id ?? chosen?.id ?? list[0]?.id ?? null;
}

/** "Personal can’t sign in". */
export function signInChoice(a: ReportAccount): ProblemChoice {
  return { label: `${a.name} can’t sign in`, kind: "signIn", accountId: a.id };
}

/** "A message from Work wasn’t sent". */
export function notSentChoice(a: ReportAccount): ProblemChoice {
  return { label: `A message from ${a.name} wasn’t sent`, kind: "notSent", accountId: a.id };
}

/** "Personal’s server answered with an error" (Calendar and Contacts, card ux-80). */
export function serverErrorChoice(a: ReportAccount): ProblemChoice {
  return { label: `${a.name}’s server answered with an error`, kind: "serverError", accountId: a.id };
}

/**
 * The problems About offers, before "Something else": each account that
 * cannot sign in, each with a message not sent, and `extra` (the problem
 * the dialog was opened from) when it is not one of them.
 */
export function problemChoices(
  accounts: readonly ReportAccount[],
  signIn: readonly number[],
  notSent: readonly number[],
  extra: ProblemChoice | null = null,
): ProblemChoice[] {
  const out: ProblemChoice[] = [];
  for (const a of accounts) if (signIn.includes(a.id)) out.push(signInChoice(a));
  for (const a of accounts) if (notSent.includes(a.id)) out.push(notSentChoice(a));
  if (extra && !out.some((c) => sameChoice(c, extra))) out.push(extra);
  return out;
}

export function sameChoice(a: ProblemChoice | null, b: ProblemChoice | null): boolean {
  if (a === null || b === null) return a === b;
  return a.kind === b.kind && a.accountId === b.accountId;
}

/**
 * The line under From: why the report does not go from the account the
 * problem is about, or that the chosen account must wait.
 */
export function fromNote(
  from: ReportAccount | null,
  about: ProblemChoice | null,
  accounts: readonly ReportAccount[],
  signIn: readonly number[],
): string | null {
  if (!from) return null;
  if (!canSend(from, signIn)) {
    return `${from.name} can’t send right now; the report waits in the Outbox until it can.`;
  }
  const subject = accounts.find((a) => a.id === about?.accountId);
  if (subject && subject.id !== from.id && !canSend(subject, signIn)) {
    const why = subject.sendingOff ? "while sending is turned off" : "until you sign in again";
    return `${subject.name} can’t send ${why}, so the report goes from ${from.name}.`;
  }
  return null;
}

/** The toast after Send. */
export function sentText(offline: boolean): string {
  return offline
    ? "You’re offline. Your report is in the Outbox and is sent when you reconnect."
    : "Report sent to Support. A copy is in Sent Items.";
}
