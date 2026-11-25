/**
 * The pure parts of the browser sign-in: OAuth 2.0 authorization code with
 * PKCE (RFC 7636) against the mail server's own authorization server (D17,
 * card p3-03). Nothing here touches the page, storage or the network, so it
 * is tested in Node.js; `session.ts` does the I/O.
 */

/** The fields of the authorization server's metadata (RFC 8414) that are used. */
export interface ServerMetadata {
  issuer: string;
  authorization_endpoint: string;
  token_endpoint: string;
  revocation_endpoint?: string;
  code_challenge_methods_supported?: string[];
  grant_types_supported?: string[];
}

export interface TokenResponse {
  access_token: string;
  refresh_token?: string;
  id_token?: string;
  token_type: string;
  /** Seconds. */
  expires_in?: number;
}

/** Scopes asked for: mail, calendars and contacts, and a refresh token. */
export const SCOPES = [
  "openid",
  "offline_access",
  "urn:ietf:params:oauth:scope:mail",
  "urn:ietf:params:oauth:scope:calendars",
  "urn:ietf:params:oauth:scope:contacts",
];

/** The access token is renewed this long before it expires, in milliseconds. */
export const REFRESH_MARGIN_MS = 60_000;

/** Lifetime assumed when the server names none, in seconds. */
const DEFAULT_LIFETIME_S = 300;

function base64url(bytes: Uint8Array): string {
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** `length` random bytes from the browser's generator, as base64url text. */
export function randomToken(length = 32): string {
  return base64url(crypto.getRandomValues(new Uint8Array(length)));
}

/** The S256 challenge of a code verifier. */
export async function challengeFor(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return base64url(new Uint8Array(digest));
}

/** Checks that the server can do what the flow needs; returns a user-facing problem or null. */
export function unsupported(meta: ServerMetadata): string | null {
  if (!meta.authorization_endpoint || !meta.token_endpoint) {
    return "The server does not describe a sign-in page.";
  }
  const methods = meta.code_challenge_methods_supported;
  if (methods && !methods.includes("S256")) {
    return "The server does not support the sign-in method nomailer needs (PKCE with S256).";
  }
  const grants = meta.grant_types_supported;
  if (grants && !grants.includes("authorization_code")) {
    return "The server does not allow signing in from a browser.";
  }
  return null;
}

export interface AuthorizationRequest {
  clientId: string;
  redirectUri: string;
  state: string;
  challenge: string;
  scopes?: string[];
  /** Pre-fills the sign-in page. */
  loginHint?: string;
}

/** The address the browser is sent to for signing in. */
export function authorizationUrl(meta: ServerMetadata, r: AuthorizationRequest): string {
  const url = new URL(meta.authorization_endpoint);
  url.searchParams.set("response_type", "code");
  url.searchParams.set("client_id", r.clientId);
  url.searchParams.set("redirect_uri", r.redirectUri);
  url.searchParams.set("scope", (r.scopes ?? SCOPES).join(" "));
  url.searchParams.set("state", r.state);
  url.searchParams.set("code_challenge", r.challenge);
  url.searchParams.set("code_challenge_method", "S256");
  if (r.loginHint) url.searchParams.set("login_hint", r.loginHint);
  return url.toString();
}

export type Callback =
  | { kind: "code"; code: string }
  | { kind: "denied"; message: string }
  | { kind: "none" };

/**
 * Reads the address the server sent the browser back to. Anything that is
 * not an answer to the request in `expected` (a missing or different state)
 * is not an answer at all and is reported as `none`, so a forged link cannot
 * complete a sign-in the user did not start.
 */
export function parseCallback(href: string, expected: { state: string; issuer: string } | null): Callback {
  const params = new URL(href).searchParams;
  if (!params.has("code") && !params.has("error")) return { kind: "none" };
  if (!expected || params.get("state") !== expected.state) return { kind: "none" };
  // RFC 9207: when the server names itself, it must be the one asked.
  const iss = params.get("iss");
  if (iss !== null && iss !== expected.issuer) return { kind: "none" };
  const error = params.get("error");
  if (error !== null) {
    return {
      kind: "denied",
      message:
        error === "access_denied"
          ? "Sign-in was cancelled."
          : `The server refused the sign-in (${error}).`,
    };
  }
  const code = params.get("code");
  return code ? { kind: "code", code } : { kind: "none" };
}

/** Form body of the request that trades the code for tokens. */
export function codeExchangeBody(p: {
  code: string;
  clientId: string;
  redirectUri: string;
  verifier: string;
}): string {
  return new URLSearchParams({
    grant_type: "authorization_code",
    code: p.code,
    client_id: p.clientId,
    redirect_uri: p.redirectUri,
    code_verifier: p.verifier,
  }).toString();
}

/** Form body of the request that renews the access token. */
export function refreshBody(p: { refreshToken: string; clientId: string }): string {
  return new URLSearchParams({
    grant_type: "refresh_token",
    refresh_token: p.refreshToken,
    client_id: p.clientId,
  }).toString();
}

/** When an access token received at `now` stops working, in milliseconds since the epoch. */
export function expiresAt(now: number, t: TokenResponse): number {
  return now + (t.expires_in ?? DEFAULT_LIFETIME_S) * 1000;
}

/** Whether the token should be renewed before it is used. */
export function needsRefresh(now: number, expires: number): boolean {
  return now >= expires - REFRESH_MARGIN_MS;
}

/** The claims of an ID token, read without checking its signature: the token came straight from the token endpoint over TLS. Null when it cannot be read. */
export function idClaims(idToken: string | undefined): Record<string, unknown> | null {
  if (!idToken) return null;
  const part = idToken.split(".")[1];
  if (!part) return null;
  try {
    const padded = part.replace(/-/g, "+").replace(/_/g, "/");
    const json = new TextDecoder().decode(Uint8Array.from(atob(padded), (c) => c.charCodeAt(0)));
    const value: unknown = JSON.parse(json);
    return value !== null && typeof value === "object" ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** The address to show for the signed-in user, from the ID token. */
export function accountName(idToken: string | undefined): string | null {
  const claims = idClaims(idToken);
  if (!claims) return null;
  for (const key of ["email", "preferred_username", "sub"]) {
    const v = claims[key];
    if (typeof v === "string" && v !== "") return v;
  }
  return null;
}

/** A user-facing text for an error answer of the token endpoint. */
export function tokenError(status: number, body: unknown): string {
  const code = body !== null && typeof body === "object" ? (body as { error?: unknown }).error : undefined;
  if (code === "invalid_grant") return "Your sign-in has expired. Sign in again.";
  if (code === "invalid_client") return "The server does not know this application. Ask the administrator to register it.";
  return `The server could not complete the sign-in (${typeof code === "string" ? code : `status ${status}`}).`;
}
