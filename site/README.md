# Website

The source of `https://nomailer.vnappmob.com`: the home page and the user docs. It is an Astro project with Starlight for the docs, separate from the app's packages (its own `package.json` and lockfile; nothing is shared with `ui/`).

| Path | Contents |
|---|---|
| `src/pages/index.astro` | Home page |
| `src/content/docs/docs/` | Docs pages in Markdown, rendered by Starlight under `/docs/` (search, sidebar from each page's `sidebar.order`, sitemap) |
| `public/` | Static files: `style.css` (home page), `app.js` (download buttons), `speed.js` and `speed/` (the search recording and its pictures), `_headers` (security and cache headers), `404.html`, icons, `og.png`, `screenshots/` |
| `scripts/screenshots.mjs` | Takes the app screenshots in `public/screenshots/` |
| `../wrangler.jsonc` | Cloudflare configuration |

## Commands

Run from the repository root.

| Task | Command |
|---|---|
| Development server | `npm --prefix site ci`, then `npm run site:dev` |
| Build into `site/dist` | `npm run site:build` |
| Retake the app screenshots (after `npm --prefix ui ci` and `npx --prefix ui playwright install webkit`) | `node site/scripts/screenshots.mjs` |
| Record the search on the home page again, after a change to search or its look (after `npm --prefix ui ci` and `npm --prefix ui run build`; needs Google Chrome and `ffmpeg`) | `node scripts/record-search.mjs` |
| Manual deploy, if ever needed (maintainers) | `npx wrangler login && npm run site:deploy` |

## Rules for the content

- The docs in `docs/` of the repository are the source of truth. The website says only what the app does in the release it links to; nothing from a later phase is presented as built.
- Screenshots use the UI's stub bridge with synthetic data (`example.test` addresses). Never use a real mailbox.
- The numbers on the home page and in the docs are read from `docs/performance/results.json` when the site is built (`src/perf.ts`); never type one in.
- The search recording is the app's own UI, core and store at true speed on synthetic mail. Its script checks what it shows; do not edit the videos by hand.
- Colours follow the app's design tokens (`ui/src/app.css`); change both together when the identity changes.
- Icons are outline icons copied from the app's set (`ui/src/lib/Icon.svelte`) into `src/components/Icon.astro`. No emoji.

## Dependencies and licences

The site's npm dependencies are used only to build the website and are never shipped in the app. Some carry licences outside the app's allow-list: lightningcss (MPL-2.0), sharp with libvips (LGPL-3.0, an optional dependency) and argparse (Python-2.0). `site/` is outside the scope of `scripts/check-npm-licences.mjs`, which checks the app's dependencies only.

## Hosting

- The build output `site/dist` is served by Cloudflare Workers static assets (no Worker code), with `public/_headers` and `public/404.html`. The configuration is `wrangler.jsonc` at the repository root.
- Cloudflare Workers Builds (Cloudflare's GitHub integration) deploys on every push to `main`. It runs `npx wrangler deploy`, which reads `wrangler.jsonc` and runs the build itself (`build.command`), so no build settings are needed in the dashboard. Pull requests get a preview URL. Nothing lives in GitHub Actions and no secrets are needed.
- The custom domain is declared in `wrangler.jsonc` (`custom_domain: true`); the first deploy creates the DNS record and the TLS certificate.
- One-time setup in the Cloudflare dashboard (the account that owns the domain's zone):
  1. Workers & Pages → Create → Import a repository → connect GitHub and grant the Cloudflare app access to the repository.
  2. Worker name: `nomailer-site` (it must match `name` in `wrangler.jsonc`).
  3. Build command: leave empty. Deploy command: `npx wrangler deploy` (the default). Root directory: `/`.
  4. Optional, under Settings → Build → Build watch paths: include `site/*` and `wrangler.jsonc`, so app-only commits do not trigger a deploy.
  5. Save and deploy.
- The download buttons call `https://api.github.com/repos/vnappmob/nomailer/releases/latest` and pick the asset by file extension (`.dmg`; `-setup.exe` or `.msi`; `.AppImage`, `.deb` or `.rpm`). If the repository is renamed or the asset names change, update `public/app.js`.
