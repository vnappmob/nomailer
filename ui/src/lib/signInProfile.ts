/**
 * The words of a sign-in profile (card p5-12): what the Add account sheet
 * and the Server tab of Account details say when the provider of the
 * servers expects an app password. Every sentence is built from the
 * profile's names; nothing here compares a provider or protocol name
 * (invariant 5). Mockups: `settings-add-account-app-password`,
 * `-app-password-refused` and `settings-acct-sheet-signin-error-app-password`.
 */
import type { SignInProfile } from "../bridge";

/** The profile when it asks for an app password, else null. */
export function appPassword(profile: SignInProfile | null | undefined): SignInProfile | null {
  return profile?.passwordKind === "app_password" ? profile : null;
}

/** The label of the password field. */
export function passwordLabel(profile: SignInProfile | null | undefined): string {
  return appPassword(profile) ? "App password" : "Password";
}

/** Under the field of the Add account sheet, before Connect. */
export function addHint(p: SignInProfile): string {
  return `Paste the code ${p.providerName} shows you.`;
}

/** The tip block of the Add account sheet, before Connect. */
export function addTip(p: SignInProfile): { title: string; text: string } {
  return {
    title: `${p.providerName} needs an app password`,
    text: `Your ${p.accountName} password won't work here. Creating an app password needs ${p.requirement}.`,
  };
}

/** The pinned block of the Add account sheet after the server refused the password. */
export function addRefused(p: SignInProfile): { title: string; text: string } {
  return {
    title: `${p.providerName} didn't accept this password`,
    text: `${p.serviceName} needs an app password here, not your ${p.accountName} password. Create one, paste it above, then Connect again.`,
  };
}

/** The pinned block of Account details when the saved app password is refused. */
export function savedRefused(p: SignInProfile): { title: string; text: string } {
  return {
    title: `${p.providerName} refused the saved app password`,
    text: `App passwords stop working when you change your ${p.accountName} password or remove the app password in your ${p.accountName}. Create a new one, paste it above, then Test and save password.`,
  };
}

/** The help line under the password field of Account details. */
export function savedHelp(p: SignInProfile): string {
  return `Kept in the system keychain. ${p.providerName} needs an app password, not your account password.`;
}

/** The text of the link to `helpUrl`. */
export const HELP_LINK = "How to create an app password";

/** A piece of a server's text: plain text, or an `https:` address that opens in the browser. */
export type TextPart = { text: string; url?: string };

/** Characters that end a sentence rather than an address, when they end it. */
const TRAILING = /[).,;:!?'"\]]+$/;

/**
 * A server's text in pieces, with each `https:` address as a link. Other
 * schemes (`http:`, `javascript:` and the rest) stay plain text.
 */
export function linkParts(text: string): TextPart[] {
  const parts: TextPart[] = [];
  const re = /https:\/\/[^\s<>"]+/gi;
  let at = 0;
  for (const m of text.matchAll(re)) {
    const start = m.index ?? 0;
    let url = m[0];
    const tail = TRAILING.exec(url)?.[0] ?? "";
    url = url.slice(0, url.length - tail.length);
    if (!isHttps(url)) continue;
    if (start > at) parts.push({ text: text.slice(at, start) });
    parts.push({ text: url, url });
    at = start + url.length;
  }
  if (at < text.length) parts.push({ text: text.slice(at) });
  return parts;
}

/** `url` is an `https:` address with a host. */
export function isHttps(url: string): boolean {
  try {
    const u = new URL(url);
    return u.protocol === "https:" && u.hostname !== "";
  } catch {
    return false;
  }
}
