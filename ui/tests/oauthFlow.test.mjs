// Unit tests for the pure parts of the web sign-in; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  SCOPES,
  accountName,
  authorizationUrl,
  challengeFor,
  codeExchangeBody,
  expiresAt,
  needsRefresh,
  parseCallback,
  randomToken,
  refreshBody,
  tokenError,
  unsupported,
} from "../src/oauth/flow.ts";

const meta = {
  issuer: "https://mail.example.test",
  authorization_endpoint: "https://mail.example.test/login",
  token_endpoint: "https://mail.example.test/auth/token",
  code_challenge_methods_supported: ["S256"],
  grant_types_supported: ["authorization_code", "refresh_token"],
};

test("the S256 challenge matches the RFC 7636 example", async () => {
  assert.equal(
    await challengeFor("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
    "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
  );
});

test("random tokens are url-safe, long enough and different", () => {
  const a = randomToken();
  const b = randomToken();
  assert.match(a, /^[A-Za-z0-9_-]{43}$/);
  assert.notEqual(a, b);
});

test("the authorization address carries PKCE and the scopes", () => {
  const url = new URL(
    authorizationUrl(meta, {
      clientId: "nomailer-web",
      redirectUri: "http://localhost:5173/oauth/callback",
      state: "s1",
      challenge: "c1",
    }),
  );
  assert.equal(url.origin + url.pathname, "https://mail.example.test/login");
  const p = url.searchParams;
  assert.equal(p.get("response_type"), "code");
  assert.equal(p.get("client_id"), "nomailer-web");
  assert.equal(p.get("redirect_uri"), "http://localhost:5173/oauth/callback");
  assert.equal(p.get("code_challenge"), "c1");
  assert.equal(p.get("code_challenge_method"), "S256");
  assert.equal(p.get("state"), "s1");
  assert.equal(p.get("scope"), SCOPES.join(" "));
  assert.equal(p.get("login_hint"), null);
});

test("a server without S256 is refused with a reason", () => {
  assert.equal(unsupported(meta), null);
  assert.match(unsupported({ ...meta, code_challenge_methods_supported: ["plain"] }), /PKCE/);
  assert.match(unsupported({ ...meta, grant_types_supported: ["device_code"] }), /browser/);
  assert.match(unsupported({ ...meta, token_endpoint: "" }), /sign-in page/);
});

test("only the answer to the request that was made is accepted", () => {
  const expected = { state: "s1", issuer: meta.issuer };
  const back = (q) => `http://localhost:5173/oauth/callback?${q}`;
  assert.deepEqual(parseCallback(back("code=abc&state=s1"), expected), { kind: "code", code: "abc" });
  assert.deepEqual(parseCallback(back("code=abc&state=other"), expected), { kind: "none" });
  assert.deepEqual(parseCallback(back("code=abc"), expected), { kind: "none" });
  assert.deepEqual(parseCallback(back("code=abc&state=s1"), null), { kind: "none" });
  assert.deepEqual(parseCallback("http://localhost:5173/", expected), { kind: "none" });
  // A different issuer named in the answer is not the server that was asked.
  assert.deepEqual(parseCallback(back("code=abc&state=s1&iss=https%3A%2F%2Fevil.example"), expected), { kind: "none" });
  assert.deepEqual(
    parseCallback(back(`code=abc&state=s1&iss=${encodeURIComponent(meta.issuer)}`), expected),
    { kind: "code", code: "abc" },
  );
});

test("a refusal by the user or the server is reported", () => {
  const expected = { state: "s1", issuer: meta.issuer };
  const denied = parseCallback("http://x.test/?error=access_denied&state=s1", expected);
  assert.equal(denied.kind, "denied");
  assert.match(denied.message, /cancelled/);
  const other = parseCallback("http://x.test/?error=invalid_scope&state=s1", expected);
  assert.match(other.message, /invalid_scope/);
});

test("request bodies are form encoded", () => {
  const body = new URLSearchParams(
    codeExchangeBody({ code: "c", clientId: "id", redirectUri: "http://localhost:5173/oauth/callback", verifier: "v" }),
  );
  assert.equal(body.get("grant_type"), "authorization_code");
  assert.equal(body.get("code_verifier"), "v");
  assert.equal(body.get("redirect_uri"), "http://localhost:5173/oauth/callback");
  const refresh = new URLSearchParams(refreshBody({ refreshToken: "r", clientId: "id" }));
  assert.equal(refresh.get("grant_type"), "refresh_token");
  assert.equal(refresh.get("refresh_token"), "r");
});

test("a token is renewed shortly before it expires", () => {
  const expires = expiresAt(1_000_000, { access_token: "a", token_type: "Bearer", expires_in: 300 });
  assert.equal(expires, 1_300_000);
  assert.equal(needsRefresh(1_000_000, expires), false);
  assert.equal(needsRefresh(1_240_001, expires), true);
  assert.equal(expiresAt(0, { access_token: "a", token_type: "Bearer" }), 300_000);
});

test("the account name comes from the ID token", () => {
  const jwt = (claims) => {
    const enc = (o) => btoa(JSON.stringify(o)).replace(/=+$/, "").replace(/\+/g, "-").replace(/\//g, "_");
    return `${enc({ alg: "ES256" })}.${enc(claims)}.sig`;
  };
  assert.equal(accountName(jwt({ email: "alice@example.test", sub: "1" })), "alice@example.test");
  assert.equal(accountName(jwt({ preferred_username: "alice", sub: "1" })), "alice");
  assert.equal(accountName(jwt({ sub: "1" })), "1");
  assert.equal(accountName(jwt({})), null);
  assert.equal(accountName("not a token"), null);
  assert.equal(accountName(undefined), null);
});

test("token endpoint errors become advice", () => {
  assert.match(tokenError(400, { error: "invalid_grant" }), /Sign in again/);
  assert.match(tokenError(401, { error: "invalid_client" }), /administrator/);
  assert.match(tokenError(500, null), /status 500/);
});
