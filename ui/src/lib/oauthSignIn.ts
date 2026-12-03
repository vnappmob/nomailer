/**
 * The words of an OAuth sign-in (card ux-62, D84): what the Add account
 * sheet, the first-run card, the Server tab of Account details and the
 * sign-in banner say while a provider's page is open in the system browser,
 * and how each problem the shell reports is shown. Every sentence is built
 * from the sign-in profile's names; nothing here compares a provider or
 * protocol name (invariant 5). Mockups: `settings-add-account-microsoft*`,
 * `settings-acct-sheet-*-microsoft*`, `mail-error-microsoft` and
 * `onb-account-microsoft`. Tested in `ui/tests/oauthSignIn.test.mjs`.
 */
import type { Account, OAuthProblem, SignInProfile } from "../bridge";

/** The profile when its method is OAuth, else null. */
export function oauthProfile(profile: SignInProfile | null | undefined): SignInProfile | null {
  return profile?.method === "oauth" ? profile : null;
}

/** The account signs in on its provider's page in the system browser. */
export function signsInWithOAuth(account: Pick<Account, "signIn">): boolean {
  return account.signIn === "oauth";
}

/** The provider's name for an account or a profile; a neutral word when the shell gave no profile. */
export function providerOf(profile: SignInProfile | null | undefined): string {
  return profile?.providerName || "your provider";
}

/**
 * The service a personal account uses, for the "turn on IMAP" advice: the
 * last of the names the profile joins with "or" ("Microsoft 365 or
 * Outlook.com" gives "Outlook.com").
 */
export function personalService(profile: SignInProfile | null | undefined): string {
  const name = profile?.serviceName ?? "";
  const parts = name.split(/\s+or\s+/);
  return parts[parts.length - 1]?.trim() || providerOf(profile);
}

/** The title of the step that opens the provider's page. */
export function signInTitle(profile: SignInProfile): string {
  return `Sign in with ${profile.providerName}`;
}

/** The hint under that title. */
export function belongsHint(profile: SignInProfile): string {
  return `Your address belongs to ${profile.serviceName}.`;
}

/** The tip block of the step. */
export function oauthTip(profile: SignInProfile): { title: string; text: string } {
  const p = profile.providerName;
  return {
    title: `${p} asks you to sign in on its own page`,
    text: `NoMailer opens it in your browser and never sees your password. ${p} may also ask for a code or an approval on your phone.`,
  };
}

/** The line about where the tokens are kept. */
export function keychainLine(profile: SignInProfile): string {
  return `What ${profile.providerName} gives NoMailer is kept in the macOS Keychain, never in NoMailer's files.`;
}

/** The line the step shows after five minutes without an answer. */
export const TIMEOUT_LINE = "The sign-in page wasn't completed. Try again.";

/** The line the web client shows for an OAuth profile. */
export const DESKTOP_ONLY = "Add this account in the NoMailer desktop app.";

/** What the primary button of an error block does. */
export type ErrorAction = "retry" | "use_signed_in" | "none";

/** A problem as an error block: its title, text, the server row and the footer's primary action. */
export interface ErrorView {
  title: string;
  text: string;
  /** The words of the text to set in bold (the two addresses of a wrong account). */
  strong?: string[];
  icon: "close" | "user";
  /** The incoming server refused the token: shown as a row, with the server's words. */
  refused?: boolean;
  serverSays?: string | null;
  primary: ErrorAction;
  /** The label of the primary button. */
  primaryLabel: string;
  /** The footer offers the profile's personal mail service (`helpUrl`). */
  openService?: string;
}

/** How the add flow shows a problem: the admin step, the no-sending step, the timeout line or an error block. */
export type ProblemView =
  | { kind: "admin"; consentUrl: string }
  | { kind: "smtp_off"; serverSays: string | null }
  | { kind: "timeout" }
  | { kind: "error"; error: ErrorView };

/**
 * The view of a problem. `adding`: the Add account flow (a wrong account
 * can be added as it is); else signing an existing account in again.
 */
export function problemView(problem: OAuthProblem, profile: SignInProfile | null | undefined, adding: boolean): ProblemView {
  const p = providerOf(profile);
  const retry = { primary: "retry" as const, primaryLabel: "Try again" };
  switch (problem.kind) {
    case "admin_approval":
      return { kind: "admin", consentUrl: problem.consentUrl };
    case "smtp_off":
      return { kind: "smtp_off", serverSays: problem.serverSays ?? null };
    case "timeout":
      return { kind: "timeout" };
    case "cancelled":
      return {
        kind: "error",
        error: {
          icon: "close",
          title: "Sign-in was cancelled.",
          text: problem.afterRequest
            ? "Try again once your admin has approved NoMailer."
            : `You closed ${p}'s page or chose not to allow NoMailer. ${adding ? "Nothing was added." : "Nothing was changed."}`,
          ...retry,
        },
      };
    case "imap_off":
      if (problem.personal) {
        const service = personalService(profile);
        return {
          kind: "error",
          error: {
            icon: "close",
            title: `Turn on IMAP in ${service}`,
            text: `${service} keeps IMAP off until you turn it on. Open ${service}, then Settings, Mail, Forwarding and IMAP, and turn on IMAP. Then try again.`,
            serverSays: problem.serverSays ?? null,
            ...retry,
            openService: service,
          },
        };
      }
      return {
        kind: "error",
        error: {
          icon: "close",
          title: "This mailbox can't be opened with IMAP.",
          text: "Your organization may have turned off IMAP for your mailbox, or the account has no mailbox. Ask your administrator.",
          refused: true,
          serverSays: problem.serverSays ?? null,
          ...retry,
        },
      };
    case "wrong_account":
      return {
        kind: "error",
        error: {
          icon: "user",
          title: "You signed in as another account",
          text: `You signed in as ${problem.signedInAs} instead of ${problem.expected}.`,
          strong: [problem.signedInAs, problem.expected],
          ...(adding ? { primary: "use_signed_in" as const, primaryLabel: `Use ${problem.signedInAs}` } : retry),
        },
      };
    case "network":
      return {
        kind: "error",
        error: {
          icon: "close",
          title: `NoMailer couldn't reach ${p}.`,
          text: "Check your internet connection, then try again. A firewall or VPN can also block the sign-in page or the reply to NoMailer.",
          ...retry,
        },
      };
    case "not_configured":
      return {
        kind: "error",
        error: {
          icon: "close",
          title: `${p} sign-in isn't available in this build.`,
          text: `This copy of NoMailer was built without a ${p} sign-in. ${adding ? "Nothing was added." : "Nothing was changed."}`,
          primary: "none",
          primaryLabel: "",
        },
      };
    case "other":
      return {
        kind: "error",
        error: { icon: "close", title: "Sign-in didn't finish.", text: problem.message, ...retry },
      };
  }
}

/** A piece of a sentence, bold or not. */
export type Piece = { text: string; strong?: boolean };

/** `text` cut into pieces at each of `strong`, which are set in bold. */
export function pieces(text: string, strong: string[] = []): Piece[] {
  const out: Piece[] = [];
  let rest = text;
  for (const word of strong) {
    const at = word ? rest.indexOf(word) : -1;
    if (at < 0) continue;
    if (at > 0) out.push({ text: rest.slice(0, at) });
    out.push({ text: word, strong: true });
    rest = rest.slice(at + word.length);
  }
  if (rest) out.push({ text: rest });
  return out;
}

/** The `mailto:` address of "Email your admin…": no recipient, a subject and the link in the body. */
export function adminMail(consentUrl: string): string {
  return `mailto:?subject=${encodeURIComponent("Please approve NoMailer")}&body=${encodeURIComponent(consentUrl)}`;
}

/** The sign-in banner's title for an account that signs in with OAuth. */
export function bannerTitle(accountName: string, profile: SignInProfile | null | undefined): string {
  return profile ? `${accountName} needs you to sign in to ${profile.providerName} again.` : `${accountName} needs you to sign in again.`;
}

/** The reason the Settings window gives for an OAuth account's sign-in error. */
export function expiredReason(profile: SignInProfile | null | undefined): string {
  return `${profile ? profile.providerName : "The provider"} needs you to sign in again.`;
}
