# 7. Deploying the web client

This guide describes how to host the NoMailer web client next to a JMAP server. It covers the layout (one origin behind a reverse proxy), the OAuth client registration, the Content Security Policy and other headers, and updating. It is written for the person who runs the mail server.

**Status of this guide.** Nothing here has been run in a production deployment. The facts about the web client come from this repository and are cited. Facts about a server's behaviour come from the reference server the project tests against (checked on 2026-11-21, see [Architecture: web sign-in](02-architecture.md#p4-web-sign-in-calendar-and-contacts-shared-search)) and are marked as such. The configuration snippets are examples that have not been run; every item marked **Unverified** needs a check on your own setup. All hostnames are placeholders in the reserved `example.test` domain.

## What you host

The web client is a static site: a built Svelte UI plus the core compiled to WebAssembly. It has no server component of its own. All mail, calendar and contact traffic is JMAP from the browser to your server, and sign-in is OAuth 2.0 against the server's own authorization server.

| Part | Where it comes from |
|---|---|
| The site | `ui/dist-web`, produced by `npm --prefix ui run build:web` |
| The core as WebAssembly | `ui/wasm-pkg`, produced by `scripts/build-web.sh` before the UI build (needs `wasm-bindgen-cli` at the version in `Cargo.lock`) |

Build steps, from a checkout:

```bash
npm ci && npm --prefix ui ci
scripts/build-web.sh
NOMAILER_OAUTH_CLIENT_ID=<client id, see below> npm --prefix ui run build:web
```

The output is `ui/dist-web`: `index.html`, hashed JavaScript and CSS files, and the `.wasm` file.

- `scripts/build-web.sh` makes a **debug** build of the core (the repository's disk rules forbid release builds as intermediate checks). The debug `.wasm` file was 16 MB when measured on 2026-11-22 (8.7 MB on 2026-11-21, before calendars and scheduling). A release build is smaller and faster; it has not been tried, and no script builds it. **Unverified:** the size and behaviour of a release build.
- The client keeps no data on the server side and nothing in the browser's storage except a few interface preferences. Mail, calendars and contacts are held in the memory of the page and are gone when the tab closes; the next visit signs in and syncs again.

## One origin

Serve the site and the JMAP server from the same origin, for example `https://mail.example.test`.

The reason is CORS. The reference server sent no CORS headers on its JMAP endpoints for most origins, and its sign-in endpoints answered a preflight only for one development origin (checked 2026-11-21). The client does not support a cross-origin setup: its discovery asks only the origin that serves the page (`/.well-known/jmap`), and it moves the session's API and download addresses onto that origin. A reverse proxy that puts the static site and the JMAP server behind one hostname removes the problem.

The proxy sends these paths to the mail server and everything else to the static files:

| Path | Purpose |
|---|---|
| `/.well-known/jmap` | JMAP discovery (RFC 8620 section 2.2) |
| `/jmap` | The session, API, upload and download paths of the reference server |
| `/.well-known/oauth-authorization-server` | Authorization server metadata (RFC 8414) |
| `/auth` | The authorization, token, revocation and registration endpoints of the reference server |

These are the paths the development proxy forwards (`ui/vite.config.ts`), which works against the reference server. Your server may publish its endpoints under other prefixes. Read the session document and the OAuth metadata, and proxy every address they list for the API, upload, download, authorization, token and revocation. **Unverified** on any server other than the reference one.

The page must also be served for the sign-in redirect: `/oauth/callback` has no file of its own, so the proxy serves `index.html` for it.

### Example: nginx

An example, not run. It assumes the mail server listens on `127.0.0.1:8080` and the built site is in `/srv/nomailer/current`.

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name mail.example.test;
    # ssl_certificate and ssl_certificate_key: your own.

    root /srv/nomailer/current;

    # The push stream: passed on as it arrives, never buffered.
    location /jmap/eventsource/ {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_buffering off;
        proxy_read_timeout 120s;    # above the 30-second ping the client asks for
    }

    # The mail server.
    location ~ ^/(\.well-known/jmap|jmap|\.well-known/oauth-authorization-server|auth)(/|$) {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Forwarded-Proto $scheme;
        client_max_body_size 30m;   # the client attaches up to 25 MB per message
        proxy_read_timeout 120s;
    }

    # Hashed files never change under the same name.
    location /assets/ {
        add_header Cache-Control "public, max-age=31536000, immutable";
        # plus the security headers below (add_header does not inherit)
    }

    # The page, and the sign-in redirect that has no file of its own.
    location / {
        try_files $uri /index.html;
        add_header Cache-Control "no-cache";
        # plus the security headers below
    }
}
```

Points to check on your own server:

- The `Host` the mail server sees. A server that builds absolute addresses from `Host` or from `X-Forwarded-*` headers must be told the public name. **Unverified:** how the reference server picks the host for the addresses in its session document.
- Upload size. The core limits an attachment to 25 MB per message; the proxy's request limit must be above that (the example uses 30 MB, an assumption) and above the server's own upload limit.
- The reference server redirects some addresses; the client follows redirects with `fetch`.
- The `.wasm` file must be served as `application/wasm`; otherwise the browser cannot compile it while streaming it. Most servers do this from the file extension. **Unverified** on yours.
- Push. The client reads the server's event stream (the session's `eventSourceUrl`, `/jmap/eventsource/` on the reference server) as one long response. A proxy that buffers responses or compresses them in blocks holds the events back until the buffer fills, and the client then learns of changes late or only from its 5-minute fallback sync; turn buffering off for that path, as in the example. The reference server sends no `X-Accel-Buffering` header that would do this for nginx (checked 2026-11-22). The idle timeout of the proxy must be above the 30-second ping the client asks for. Each open tab keeps one stream open; over HTTP/1.1 a browser allows about six connections per host, so serve the site over HTTP/2. **Unverified:** the example above was not run; the development proxy (`ui/vite.config.ts`) passed the stream on unbuffered in the check described in the architecture document.
- The mail server's own web pages (an administration interface, for example) may use paths that collide with the static site. Keep them on another host name.

## OAuth client registration

The client is a **public client** (it holds no secret) using the authorization code flow with PKCE (RFC 7636, method `S256`). The authorization server must be the mail server's own, reachable at the site's origin, and its metadata must advertise `S256`: the client refuses a server that does not. The client asks for these scopes (`ui/src/oauth/flow.ts`): `openid`, `offline_access`, `urn:ietf:params:oauth:scope:mail`, `urn:ietf:params:oauth:scope:calendars` and `urn:ietf:params:oauth:scope:contacts`.

The client does not register itself. The server's administrator registers it once per deployment origin. If the server's metadata lists a `registration_endpoint`, the standard way is dynamic client registration (RFC 7591) with this document:

```json
{
  "client_name": "NoMailer web",
  "redirect_uris": ["https://mail.example.test/oauth/callback"],
  "token_endpoint_auth_method": "none",
  "grant_types": ["authorization_code", "refresh_token"],
  "response_types": ["code"],
  "scope": "openid offline_access urn:ietf:params:oauth:scope:mail urn:ietf:params:oauth:scope:calendars urn:ietf:params:oauth:scope:contacts"
}
```

For example, with the registration address from the metadata:

```bash
curl -sS -X POST https://mail.example.test/auth/register \
  -H 'Content-Type: application/json' \
  -d @client.json
```

The answer contains the `client_id`. Build the site with it (`NOMAILER_OAUTH_CLIENT_ID`, above): the value is compiled into the page, so a new client id needs a new build. The default, `nomailer-web`, is a placeholder.

- **Redirect address.** Exactly `{origin}/oauth/callback`, with `https` in production. The page builds it from its own origin, so a registration for `https://mail.example.test` does not work from another host name or from the same site under a different port.
- **Issuer.** The page fetches the metadata from its own origin and, when the sign-in answer carries an `iss` parameter, accepts the answer only if it equals the `issuer` in that metadata. Keep the issuer equal to the address the browser uses.
- **What the reference server did (checked 2026-11-21, pre-production).** It lists authorization code with `S256`, refresh token and device code. Its registration endpoint was `/auth/register` and sent no CORS headers, so registration from a browser page fails; use a command-line client or the administration interface. It accepted `http` redirect addresses only for `127.0.0.1` and `[::1]` and for private-use schemes, so a production registration uses `https`. An unregistered client id was refused with `invalid_client`.
- **Checked 2026-11-22 (pre-production):** access tokens last 3,600 seconds; a refresh rotates the refresh token; the metadata lists `revocation_endpoint`, and revoking either token of a sign-in ends both. The client renews the access token a minute before it expires, renews at once when the server refuses it, and at sign-out revokes the refresh token and then the access token (`token_type_hint` set on each).
- **Unverified:** a denied consent, and a registration for a production `https` origin. Another server may require other fields in the registration, or may not implement RFC 7591 at all; then register the client with that server's own tools using the same values.

The access token and the refresh token are held in the page's memory only. A reload or a closed tab ends the sign-in and the next visit goes through the server's sign-in page again, which may sign the user in at once if the server keeps its own session.

## Content Security Policy and headers

The desktop app runs under a strict policy (`apps/desktop/tauri.conf.json`). The web client can use the same ideas with two changes: the WebAssembly module needs `'wasm-unsafe-eval'`, and the network is the page's own origin. A starting point, **not yet tried in a browser**:

```
Content-Security-Policy:
  default-src 'self';
  script-src 'self' 'wasm-unsafe-eval';
  style-src 'self';
  style-src-elem 'self' 'unsafe-inline';
  style-src-attr 'unsafe-inline';
  img-src 'self' data: blob: https:;
  font-src 'self' data:;
  connect-src 'self';
  object-src 'none';
  base-uri 'none';
  form-action 'self';
  frame-ancestors 'none'
```

- `connect-src 'self'` is enough because every JMAP request goes to the page's origin. The sign-in itself is a redirect (a navigation, not a request), so `form-action` does not matter for it; `form-action 'self'` is a conservative choice.
- `style-src-attr 'unsafe-inline'` follows the desktop policy, which allows style attributes (the UI sets some).
- `img-src blob:` lets the attachment preview show a picture from the bytes the page already holds; the PDF preview runs PDF.js in a worker loaded from the site itself (covered by `script-src 'self'`), and needs no `'unsafe-eval'` (card p4-22, D47).
- Mail is shown in `<iframe sandbox="allow-same-origin" srcdoc=…>` (no `allow-scripts`, so no script runs; same origin only lets the page read the message's height, see D36) with its own policy inside the document (`default-src 'none'`, no scripts, no remote images by default; invariant 7). A frame made from `srcdoc` inherits the page's policy, and both policies apply to it (D48). The page's policy must therefore allow what the message's policy allows: `style-src-elem 'unsafe-inline'` for the message's `<style>` blocks (also used for the text size and the print layout) and `font-src data:` for fonts the message embeds. Without them messages show without their styles; this was found in the desktop app's own WKWebView (card qa-1.0) and applies to every browser that follows the specification. `style-src` itself keeps `'self'` only. The web client loads a message's remote images only after the reader presses Show images on it (not remembered, no trust list; D52), so `img-src` includes `https:` as the desktop app's does; the message's own policy admits `https:` images only after that choice, and the main page shows no remote image (`safeImageSrc`).
- Send the policy as an HTTP header, not a `<meta>` element.

Other headers worth sending on every response of the static site (all standard; none specific to NoMailer):

| Header | Value | Why |
|---|---|---|
| `Strict-Transport-Security` | `max-age=31536000` | Browsers use HTTPS only. Choose `includeSubDomains` and `preload` knowingly |
| `X-Content-Type-Options` | `nosniff` | The browser trusts the declared types |
| `Referrer-Policy` | `no-referrer` | Nothing about the page leaks in a `Referer` |
| `Permissions-Policy` | `camera=(), microphone=(), geolocation=()` | The client uses none of them. Notifications are not listed because the reminder opt-in needs them |
| `Cross-Origin-Opener-Policy` | `same-origin` | **Unverified** with the sign-in redirect; it is a navigation, not a popup, so it should not matter |
| `Cache-Control` | `no-cache` on `index.html`, `public, max-age=31536000, immutable` on `/assets/` | See "Updating" |

Attachments are the mail server's files on the page's own origin. The client fetches them with its token and never navigates to a download address, but a download that a browser renders (an HTML or SVG attachment served inline) would run on the client's origin if a session cookie ever authorized it. Make the proxy send these headers on the session's download path (`/jmap/download/` on the reference server), whatever the mail server sends:

| Header | Value |
|---|---|
| `Content-Disposition` | `attachment` |
| `X-Content-Type-Options` | `nosniff` |
| `Content-Security-Policy` | `sandbox; default-src 'none'` |

In nginx this is a `location /jmap/download/` block like the mail server's, with `proxy_hide_header` for each of the three and `add_header … always` for the values above. **Unverified:** what the reference server sends on its download path, and whether it accepts a cookie there.

Use HTTPS only. The client accepts plain `http` for loopback addresses so that development works; nothing in production should.

The browser's `localStorage` holds interface preferences (theme, density, the opt-in to reminder notifications). It never holds mail, tokens or passwords. The only value that survives the sign-in redirect is the one-time PKCE verifier and `state` in `sessionStorage`, removed when the answer is read.

## Updating

The site has no service worker and no offline cache, so an update is a file swap.

1. Build the new version as above, with the same client id.
2. Copy it to a new directory next to the current one (for example `/srv/nomailer/2027-01-15`).
3. Switch the `current` symlink to it. The swap is one rename; a half-copied site is never served.
4. Keep the previous directory (or at least its `assets/`) until open tabs are gone. A tab that loaded the old page and later asks for a file that no longer exists would break; hashed file names never clash, so serving old and new `assets/` side by side is safe.
5. Open tabs keep running the old version until they are reloaded. Nothing else notifies them, and a reload signs in again. **Unverified:** how the page behaves if the old WebAssembly module and a new server version disagree; the client talks standard JMAP, so only a server change would matter.

To roll back, switch the symlink to the previous directory.

When the client id, the origin or the redirect address changes, register a new client first, rebuild, then switch.

## Checklist

- The site and the JMAP server answer on one origin over HTTPS.
- `/.well-known/jmap` and the OAuth metadata answer at that origin; the metadata lists `S256`.
- The client is registered as a public client with the exact redirect address, and the site was built with its id.
- The proxy serves `index.html` for `/oauth/callback` and sends the `.wasm` file as `application/wasm`.
- The upload limit is above 25 MB.
- A first sign-in with a test account reaches the mailbox, calendar and contacts. (This is the check that has not been made on a production origin.)
- The security headers and the policy are in place, and the messages still show their styles.
- The download path is served as an attachment, with `nosniff` and a sandbox policy.

## What is not covered

Running the mail server itself, TLS certificates, load balancing, and anything specific to one server product. The desktop app does not need any of this. Cross-origin hosting (the site on one host name and the server on another) would need the server to send CORS headers and is not supported by the client.
