// Tests of the browser sign-in session: renewal, refresh token rotation,
// refusal, sign-out and revocation. The page, the storage and the network
// are stubbed; run with `npm --prefix ui test`.
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

const ORIGIN = "http://127.0.0.1:5173";
let now = 1_000_000;
let calls = [];
let answers = [];
let store = new Map();
let assigned = [];

Date.now = () => now;
globalThis.sessionStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => void store.set(k, v),
  removeItem: (k) => void store.delete(k),
};
globalThis.fetch = async (url, init) => {
  calls.push({ url: String(url), init });
  const next = answers.shift();
  if (next instanceof Error) throw next;
  if (!next) throw new Error(`unexpected request to ${url}`);
  const gate = next.gate;
  if (gate) await gate;
  return { ok: next.status < 400, status: next.status, json: async () => next.body };
};

function page(href) {
  const url = new URL(href);
  globalThis.window = {
    location: { origin: url.origin, pathname: url.pathname, href: url.href, assign: (u) => assigned.push(u) },
    history: { replaceState: () => {} },
  };
}

const session = await import("../src/oauth/session.ts");
const AUTH = {
  issuer: ORIGIN,
  token_endpoint: `${ORIGIN}/auth/token`,
  revocation_endpoint: `${ORIGIN}/auth/revoke`,
  authorization_endpoint: `${ORIGIN}/authorize`,
  code_challenge_methods_supported: ["S256"],
  grant_types_supported: ["authorization_code", "refresh_token"],
};
const idToken = (email) =>
  `x.${Buffer.from(JSON.stringify({ email })).toString("base64url")}.y`;
const ok = (body) => ({ status: 200, body });
const form = (call) => Object.fromEntries(new URLSearchParams(call.init.body));

/** Signs in through the code exchange, as the redirect would end. */
async function signIn({ expiresIn = 3600, refresh = "r1" } = {}) {
  store.set(
    "nomailer.oauth.pending",
    JSON.stringify({
      state: "s",
      verifier: "v",
      issuer: ORIGIN,
      tokenEndpoint: AUTH.token_endpoint,
      revocationEndpoint: AUTH.revocation_endpoint,
    }),
  );
  page(`${ORIGIN}/oauth/callback?code=c&state=s&iss=${encodeURIComponent(ORIGIN)}`);
  answers.push(ok({ access_token: "a1", ...(refresh ? { refresh_token: refresh } : {}), expires_in: expiresIn, id_token: idToken("t@example.test") }));
  const name = await session.resume();
  assert.equal(name, "t@example.test");
  calls = [];
}

beforeEach(async () => {
  await session.signOut().catch(() => {});
  now = 1_000_000;
  calls = [];
  answers = [];
  store = new Map();
  assigned = [];
  page(`${ORIGIN}/`);
});

test("a valid token is used as it is, with no request", async () => {
  await signIn();
  assert.equal(await session.accessToken(), "a1");
  assert.equal(calls.length, 0);
});

test("a token about to expire is renewed, and the rotated refresh token is the one used next", async () => {
  await signIn({ expiresIn: 3600 });
  now += 3600_000 - 30_000; // inside the one-minute margin
  answers.push(ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }));
  assert.equal(await session.accessToken(), "a2");
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, `${ORIGIN}/auth/token`);
  assert.deepEqual(form(calls[0]), { grant_type: "refresh_token", refresh_token: "r1", client_id: session.CLIENT_ID });
  now += 3600_000;
  answers.push(ok({ access_token: "a3", expires_in: 3600 })); // this answer sends no new refresh token
  assert.equal(await session.accessToken(), "a3");
  assert.equal(form(calls[1]).refresh_token, "r2");
  now += 3600_000;
  answers.push(ok({ access_token: "a4", expires_in: 3600 }));
  assert.equal(await session.accessToken(), "a4");
  assert.equal(form(calls[2]).refresh_token, "r2", "an answer without a refresh token keeps the old one");
});

test("simultaneous callers share one renewal", async () => {
  await signIn({ expiresIn: 10 });
  answers.push(ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }));
  const [x, y, z] = await Promise.all([session.accessToken(), session.accessToken(), session.accessToken()]);
  assert.deepEqual([x, y, z], ["a2", "a2", "a2"]);
  assert.equal(calls.length, 1);
});

test("a refused refresh token ends the sign-in: the next call asks to sign in again", async () => {
  await signIn({ expiresIn: 10 });
  answers.push({ status: 400, body: { error: "invalid_grant" } });
  await assert.rejects(session.accessToken(), /Sign in again/);
  assert.equal(session.signedIn(), false);
  await assert.rejects(session.accessToken(), /not signed in/i);
  assert.equal(calls.length, 1, "no further request is made");
});

test("a lost connection during renewal keeps the sign-in for another try", async () => {
  await signIn({ expiresIn: 10 });
  answers.push(new TypeError("network"));
  await assert.rejects(session.accessToken(), /Could not reach the server/);
  assert.equal(session.signedIn(), true);
  answers.push(ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }));
  assert.equal(await session.accessToken(), "a2");
});

test("a server error during renewal keeps the sign-in too", async () => {
  await signIn({ expiresIn: 10 });
  answers.push({ status: 503, body: { error: "temporarily_unavailable" } });
  await assert.rejects(session.accessToken());
  assert.equal(session.signedIn(), true);
});

test("an expired token without a refresh token asks to sign in again", async () => {
  await signIn({ expiresIn: 10, refresh: null });
  await assert.rejects(session.accessToken(), /expired/);
  assert.equal(session.signedIn(), false);
});

test("sign-out drops the tokens, clears stored values and revokes the refresh token", async () => {
  await signIn();
  store.set("nomailer.oauth.pending", "left over");
  answers.push({ status: 200, body: {} });
  await session.signOut();
  assert.equal(session.signedIn(), false);
  assert.equal(store.size, 0);
  await assert.rejects(session.accessToken(), /not signed in/i);
  assert.equal(calls.length, 2);
  assert.equal(calls[0].url, `${ORIGIN}/auth/revoke`);
  assert.deepEqual(form(calls[0]), { token: "r1", token_type_hint: "refresh_token", client_id: session.CLIENT_ID });
  assert.equal(calls[1].url, `${ORIGIN}/auth/revoke`);
  assert.deepEqual(form(calls[1]), { token: "a1", token_type_hint: "access_token", client_id: session.CLIENT_ID });
});

test("sign-out still signs out when the revocation request fails, and still revokes the access token", async () => {
  await signIn();
  answers.push(new TypeError("network"));
  answers.push({ status: 503, body: {} });
  await session.signOut();
  assert.equal(session.signedIn(), false);
  assert.equal(calls.length, 2);
  assert.equal(form(calls[1]).token, "a1");
});

test("sign-out sends no revocation when the server offers none", async () => {
  store.set(
    "nomailer.oauth.pending",
    JSON.stringify({ state: "s", verifier: "v", issuer: ORIGIN, tokenEndpoint: AUTH.token_endpoint, revocationEndpoint: null }),
  );
  page(`${ORIGIN}/oauth/callback?code=c&state=s&iss=${encodeURIComponent(ORIGIN)}`);
  answers.push(ok({ access_token: "a1", refresh_token: "r1", expires_in: 3600 }));
  await session.resume();
  calls = [];
  await session.signOut();
  assert.equal(calls.length, 0);
  assert.equal(session.signedIn(), false);
});

test("a renewal that finishes after sign-out does not bring the tokens back", async () => {
  await signIn({ expiresIn: 10 });
  let release;
  const gate = new Promise((r) => (release = r));
  answers.push({ ...ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }), gate });
  const pending = session.accessToken();
  answers.push({ status: 200, body: {} }); // the revocation
  await session.signOut();
  release();
  await assert.rejects(pending);
  assert.equal(session.signedIn(), false);
});

test("a token the server refused is renewed at once, even before it is due", async () => {
  await signIn({ expiresIn: 3600 });
  answers.push(ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }));
  assert.equal(await session.accessToken("a1"), "a2");
  assert.equal(calls.length, 1);
  assert.deepEqual(form(calls[0]), { grant_type: "refresh_token", refresh_token: "r1", client_id: session.CLIENT_ID });
  // A caller that still reports the old token gets the new one without another renewal.
  assert.equal(await session.accessToken("a1"), "a2");
  assert.equal(calls.length, 1);
});

test("callers whose token was refused at the same time share one renewal", async () => {
  await signIn({ expiresIn: 3600 });
  answers.push(ok({ access_token: "a2", refresh_token: "r2", expires_in: 3600 }));
  const all = await Promise.all([session.accessToken("a1"), session.accessToken("a1")]);
  assert.deepEqual(all, ["a2", "a2"]);
  assert.equal(calls.length, 1);
});

test("a refused token whose renewal is refused too ends the sign-in", async () => {
  await signIn({ expiresIn: 3600 });
  answers.push({ status: 400, body: { error: "invalid_grant" } });
  await assert.rejects(session.accessToken("a1"), /Sign in again/);
  assert.equal(session.signedIn(), false);
});

test("a refused token without a refresh token ends the sign-in", async () => {
  await signIn({ expiresIn: 3600, refresh: null });
  await assert.rejects(session.accessToken("a1"), /Sign in again/);
  assert.equal(session.signedIn(), false);
  assert.equal(calls.length, 0);
});

test("a renewal that cannot reach the server is marked transient, a refused one is not", async () => {
  await signIn({ expiresIn: 10 });
  answers.push(new TypeError("network"));
  await assert.rejects(session.accessToken(), (e) => e.transient === true);
  answers.push({ status: 400, body: { error: "invalid_grant" } });
  await assert.rejects(session.accessToken(), (e) => e.transient === false);
});

test("sign-out without a refresh token revokes the access token", async () => {
  await signIn({ refresh: null });
  answers.push({ status: 200, body: {} });
  await session.signOut();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, `${ORIGIN}/auth/revoke`);
  assert.deepEqual(form(calls[0]), { token: "a1", token_type_hint: "access_token", client_id: session.CLIENT_ID });
});

for (const status of [408, 429]) {
  test(`a renewal answered with ${status} keeps the sign-in for another try`, async () => {
    await signIn({ expiresIn: 10 });
    answers.push({ status, body: { error: "slow_down" } });
    await assert.rejects(session.accessToken(), (e) => e.transient === true);
    assert.equal(session.signedIn(), true);
  });
}

test("a renewal answered with 401 invalid_client ends the sign-in", async () => {
  await signIn({ expiresIn: 10 });
  answers.push({ status: 401, body: { error: "invalid_client" } });
  await assert.rejects(session.accessToken(), (e) => e.transient === false);
  assert.equal(session.signedIn(), false);
});

test("a finished renewal does not clear a newer one", async () => {
  await signIn({ expiresIn: 10 });
  let releaseFirst;
  const gate = new Promise((r) => (releaseFirst = r));
  answers.push({ ...ok({ access_token: "a2", refresh_token: "r2", expires_in: 10 }), gate });
  const first = session.accessToken();
  // Sign out and in again while the first renewal is still out.
  answers.push({ status: 200, body: {} }, { status: 200, body: {} });
  await session.signOut();
  await signIn({ expiresIn: 10, refresh: "r9" });
  let releaseSecond;
  const gate2 = new Promise((r) => (releaseSecond = r));
  answers.push({ ...ok({ access_token: "a10", refresh_token: "r10", expires_in: 3600 }), gate: gate2 });
  const second = session.accessToken();
  releaseFirst();
  await assert.rejects(first);
  // The second renewal is still the one shared with new callers.
  const third = session.accessToken();
  releaseSecond();
  assert.equal(await second, "a10");
  assert.equal(await third, "a10");
  assert.equal(calls.filter((c) => form(c).grant_type === "refresh_token").length, 1);
});
