/**
 * Browser sign-in of the web client: the I/O around `flow.ts` (card p3-03,
 * D17). The access and refresh tokens live in this module's memory only
 * (architecture document, "P4: web shell foundation"); a reload signs the
 * user in again through the server's own sign-in page, which usually
 * answers at once. Only the one-time PKCE values survive the redirect, in
 * `sessionStorage`, and are removed when the answer arrives.
 */

import {
  type ServerMetadata,
  type TokenResponse,
  authorizationUrl,
  accountName,
  challengeFor,
  codeExchangeBody,
  expiresAt,
  needsRefresh,
  parseCallback,
  randomToken,
  refreshBody,
  tokenError,
  unsupported,
} from "./flow.ts";

/** The client id the server's administrator registered for the web client. */
declare const __NOMAILER_OAUTH_CLIENT_ID__: string;
export const CLIENT_ID = typeof __NOMAILER_OAUTH_CLIENT_ID__ === "string" ? __NOMAILER_OAUTH_CLIENT_ID__ : "nomailer-web";

/** Where the server sends the browser back; the web page handles this path. */
export const CALLBACK_PATH = "/oauth/callback";

const PENDING_KEY = "nomailer.oauth.pending";

declare const __NOMAILER_OAUTH_ISSUER__: string;

interface Pending {
  state: string;
  verifier: string;
  issuer: string;
  tokenEndpoint: string;
  revocationEndpoint: string | null;
}

interface Tokens {
  access: string;
  refresh: string | null;
  expires: number;
  tokenEndpoint: string;
  revocationEndpoint: string | null;
}

let tokens: Tokens | null = null;
let renewing: Promise<string> | null = null;
/** Counts sign-outs and failed renewals, so an answer that arrives after one cannot bring the tokens back. */
let epoch = 0;

/**
 * The server whose sign-in page is used: the one that serves this page, or
 * in development the one named by `NOMAILER_WEB_PROXY`.
 */
function serverBase(): string {
  const configured = typeof __NOMAILER_OAUTH_ISSUER__ === "string" ? __NOMAILER_OAUTH_ISSUER__ : "";
  return configured !== "" ? configured : window.location.origin;
}

export const redirectUri = () => `${window.location.origin}${CALLBACK_PATH}`;

function readPending(): Pending | null {
  try {
    const text = sessionStorage.getItem(PENDING_KEY);
    return text ? (JSON.parse(text) as Pending) : null;
  } catch {
    return null;
  }
}

function clearPending() {
  try {
    sessionStorage.removeItem(PENDING_KEY);
  } catch {
    // Nothing was stored.
  }
}

/**
 * In development the server is another origin that allows no CORS for this
 * one, so its endpoints are reached through the page's own origin, which the
 * Vite proxy forwards. In production the server is the page's origin.
 */
function viaPage(endpoint: string): string {
  if (serverBase() === window.location.origin) return endpoint;
  const url = new URL(endpoint);
  return `${window.location.origin}${url.pathname}${url.search}`;
}

/** An error of the token endpoint; `transient` when asking again later may work (no connection, server error). */
export class TokenRequestError extends Error {
  readonly transient: boolean;
  constructor(message: string, transient: boolean) {
    super(message);
    this.transient = transient;
  }
}

async function postForm(endpoint: string, body: string): Promise<TokenResponse> {
  let response: Response;
  try {
    response = await fetch(viaPage(endpoint), {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" },
      body,
      credentials: "omit",
    });
  } catch {
    throw new TokenRequestError("Could not reach the server to sign in. Check your connection and try again.", true);
  }
  let json: unknown = null;
  try {
    json = await response.json();
  } catch {
    // The error text below covers a body that is not JSON.
  }
  if (!response.ok || json === null || typeof (json as TokenResponse).access_token !== "string") {
    // A server error, a timeout or rate limiting may pass; any other refusal
    // (`invalid_grant`, `invalid_client`) ends the sign-in.
    const transient = response.status >= 500 || response.status === 408 || response.status === 429;
    throw new TokenRequestError(tokenError(response.status, json), transient);
  }
  return json as TokenResponse;
}

function keep(
  t: TokenResponse,
  endpoints: { tokenEndpoint: string; revocationEndpoint: string | null },
  previousRefresh: string | null = null,
) {
  tokens = {
    access: t.access_token,
    // A refresh answer may leave the refresh token as it was; one that sends a new one replaces it (rotation).
    refresh: t.refresh_token ?? previousRefresh,
    expires: expiresAt(Date.now(), t),
    ...endpoints,
  };
}

/** Whether tokens are held. */
export const signedIn = () => tokens !== null;

/**
 * Sends the browser to the server's sign-in page. The page is left, so the
 * promise settles only if something fails before that.
 */
export async function begin(loginHint?: string): Promise<void> {
  const base = serverBase();
  let meta: ServerMetadata;
  try {
    const response = await fetch(viaPage(`${base}/.well-known/oauth-authorization-server`), {
      headers: { Accept: "application/json" },
      credentials: "omit",
    });
    if (!response.ok) throw new Error(String(response.status));
    meta = (await response.json()) as ServerMetadata;
  } catch {
    throw new Error("This server does not offer browser sign-in, or could not be reached.");
  }
  const problem = unsupported(meta);
  if (problem) throw new Error(problem);
  const verifier = randomToken(48);
  const state = randomToken(24);
  const pending: Pending = {
    state,
    verifier,
    issuer: meta.issuer,
    tokenEndpoint: meta.token_endpoint,
    revocationEndpoint: meta.revocation_endpoint ?? null,
  };
  try {
    sessionStorage.setItem(PENDING_KEY, JSON.stringify(pending));
  } catch {
    throw new Error("The browser does not let nomailer keep the sign-in between pages. Allow site data and try again.");
  }
  window.location.assign(
    authorizationUrl(meta, {
      clientId: CLIENT_ID,
      redirectUri: redirectUri(),
      state,
      challenge: await challengeFor(verifier),
      loginHint,
    }),
  );
}

/**
 * Finishes a sign-in when the page was opened by the server's answer: trades
 * the code for tokens and returns the user's address. Returns null when the
 * page is not such an answer.
 */
export async function resume(): Promise<string | null> {
  if (window.location.pathname !== CALLBACK_PATH) return null;
  const pending = readPending();
  const answer = parseCallback(
    window.location.href,
    pending ? { state: pending.state, issuer: pending.issuer } : null,
  );
  // Whatever happens next, the address and the one-time values are done with.
  window.history.replaceState(null, "", "/");
  if (answer.kind === "none" || !pending) return null;
  clearPending();
  if (answer.kind === "denied") throw new Error(answer.message);
  const t = await postForm(
    pending.tokenEndpoint,
    codeExchangeBody({
      code: answer.code,
      clientId: CLIENT_ID,
      redirectUri: redirectUri(),
      verifier: pending.verifier,
    }),
  );
  keep(t, { tokenEndpoint: pending.tokenEndpoint, revocationEndpoint: pending.revocationEndpoint });
  return accountName(t.id_token);
}

/**
 * An access token that is valid now, renewed first when it is about to
 * expire. `rejected` is a token the server has just refused (revoked, or
 * expired early): when it is still the one held, it is renewed at once,
 * whatever its expiry says; when a renewal has already replaced it, the new
 * token is returned. Rejects with advice when the user has to sign in again;
 * the error is a `TokenRequestError` with `transient` set when the server
 * could not be reached, so the caller can tell a lost connection from a
 * refused sign-in.
 */
export function accessToken(rejected?: string): Promise<string> {
  const held = tokens;
  if (!held) return Promise.reject(new Error("You are not signed in. Sign in again."));
  const refused = rejected !== undefined && rejected === held.access;
  if (!refused && !needsRefresh(Date.now(), held.expires)) return Promise.resolve(held.access);
  if (renewing) return renewing;
  if (!held.refresh) {
    tokens = null;
    return Promise.reject(
      new Error(
        refused ? "The server no longer accepts this sign-in. Sign in again." : "Your sign-in has expired. Sign in again.",
      ),
    );
  }
  const refresh = held.refresh;
  const started = epoch;
  const renewal: Promise<string> = postForm(held.tokenEndpoint, refreshBody({ refreshToken: refresh, clientId: CLIENT_ID }))
    .then((t) => {
      // Signed out while the request was out: the answer is dropped.
      if (started !== epoch) throw new Error("You are not signed in. Sign in again.");
      keep(t, { tokenEndpoint: held.tokenEndpoint, revocationEndpoint: held.revocationEndpoint }, refresh);
      return t.access_token;
    })
    .catch((e: unknown) => {
      // A refused refresh token ends the sign-in; a connection problem keeps it for the next try.
      if (started === epoch && !(e instanceof TokenRequestError && e.transient)) {
        epoch += 1;
        tokens = null;
      }
      throw e;
    })
    .finally(() => {
      // A sign-out and a new sign-in may have started another renewal meanwhile.
      if (renewing === renewal) renewing = null;
    });
  renewing = renewal;
  return renewal;
}

/** Forgets the tokens and asks the server to revoke them. */
export async function signOut(): Promise<void> {
  const held = tokens;
  tokens = null;
  epoch += 1;
  renewing = null;
  clearPending();
  if (!held?.revocationEndpoint) return;
  // Both tokens: RFC 7009 lets a server keep access tokens alive after their
  // refresh token is revoked (the reference server does not, checked
  // 2026-11-22). A failure is ignored; the tokens expire by themselves.
  const revoke: [string, string][] = [];
  if (held.refresh) revoke.push([held.refresh, "refresh_token"]);
  revoke.push([held.access, "access_token"]);
  for (const [token, hint] of revoke) {
    try {
      await fetch(viaPage(held.revocationEndpoint), {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ token, token_type_hint: hint, client_id: CLIENT_ID }).toString(),
        credentials: "omit",
      });
    } catch {
      // Ignored, as above.
    }
  }
}
