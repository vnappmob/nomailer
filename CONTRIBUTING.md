# Contributing to NoMailer

Thank you for your interest in NoMailer.

## Current stage

The mail MVP is built on macOS (D22) and work continues on the P1 and P2 items listed in the [roadmap](docs/03-roadmap.md). The build and test commands are listed in [AGENTS.md](AGENTS.md#commands) and summarised below. The most useful contributions right now are:

- **Design feedback.** Read the documents in [`docs/`](docs/README.md) and open an issue if something is unclear, incorrect or missing.
- **Protocol and interoperability knowledge.** Experience with JMAP, IMAP server quirks, PST files, iCalendar recurrence or meeting-invitation interoperability is especially valuable.
- **Real-world test cases.** Descriptions of mail, calendar or contact data that commonly breaks clients. Please do not attach private data.

Code contributions will open once the architecture has been confirmed at the end of phase P0 of the [roadmap](docs/03-roadmap.md). This document will be updated with contribution instructions for code at that point.

## Before you open an issue

- Search existing issues first.
- For a design question, link to the document and section you are referring to.
- For a feature request, check [Vision and scope](docs/01-vision-and-scope.md). Items listed as out of scope are unlikely to be accepted.

## How decisions are made

Significant decisions are recorded in the [decision log](docs/05-risks-and-decisions.md#decision-log). To propose changing one, open an issue that names the decision and explains what has changed since it was made. Accepted changes are added as a new entry that supersedes the old one.

## Guidelines for future code contributions

These apply once the repository accepts code:

- Keep changes focused. One logical change per pull request.
- Follow the constraints in [Architecture](docs/02-architecture.md#constraints-that-keep-the-core-portable-to-the-web). The core must build for both native and `wasm32` targets.
- Add tests for new behaviour. Protocol code needs tests against recorded server responses.
- Write code comments, commit messages and documentation in English.
- Sign off every commit (see [Sign-off](#sign-off-developer-certificate-of-origin)).
- Do not include real email addresses, message content or credentials in tests or fixtures.

### Build and test

Requirements: the stable Rust toolchain with the `wasm32-unknown-unknown` target, Node.js with npm, `cargo-deny` (`cargo install cargo-deny --version 0.21.0 --locked`), and on macOS the Xcode command line tools.

```bash
scripts/ci.sh
```

runs the full local check (formatting, lints and tests for native and `wasm32`, the UI typecheck and build, the architecture invariant checks, the desktop shell build, the licence checks, and the known-vulnerability checks of Rust and npm dependencies, which need the network). `scripts/ci.sh --fast` skips the desktop shell build. A new advisory can fail the check without any change of yours: update the crate or package, or, when no fix exists and it does not affect NoMailer, add an `ignore` entry with a reason to `deny.toml`. Run it before every commit; until the repository is published it is the CI (D18).

### Running the app without touching your own mail

Set `NOMAILER_DATA_DIR` to an empty temporary directory whenever you run the desktop app or a test harness against a test server. The app then keeps its database and settings there and uses a separate Keychain service (`com.vnappmob.nomailer.test`), so it can neither open nor overwrite your real accounts:

```bash
NOMAILER_DATA_DIR="$(mktemp -d)" scripts/run-desktop.sh
```

For day-to-day work, `npm run tauri dev` (or `pnpm tauri dev`) from the repository root starts the Vite dev server of `ui/` and the desktop shell, rebuilds and restarts the shell when Rust code changes, and hot-reloads UI changes. Install the dependencies once with `npm ci` and `npm --prefix ui ci`. A dev run is an unbundled binary, so on macOS the Keychain asks again after every rebuild unless the binary is signed with a stable identity: set `NOMAILER_SIGN_IDENTITY` (see `security find-identity -v -p codesigning`) and point Cargo's runner at `scripts/dev-sign-run.sh` in your own, untracked configuration; the header of the script shows how.

```bash
NOMAILER_DATA_DIR="$(mktemp -d)" npm run tauri dev
```

Never point a test at the real data directory.

## Releasing

This section is for maintainers. Releases are GitHub Releases built by `.github/workflows/release.yml` (D54); the design is in `docs/02-architecture.md`, "Releases and automatic updates". Versions follow Semantic Versioning, and one version number lives in `package.json`, `ui/package.json` and `[workspace.package]` in `Cargo.toml`; `apps/desktop/tauri.conf.json` reads `package.json`. The workflow refuses a tag that differs from them.

### Cutting a release

```bash
git checkout main && git pull
scripts/bump-version.sh 0.2.0
# CHANGELOG.md: move the "Unreleased" entries under "## [0.2.0] - YYYY-MM-DD"
scripts/ci.sh
node scripts/perf-record.mjs --release && node scripts/perf-record.mjs --update-doc   # see below
git commit -s -am "chore(release): v0.2.0"
git tag v0.2.0
git push && git push origin v0.2.0
gh release create v0.2.0 --draft --verify-tag --title "nomailer v0.2.0" --notes "See CHANGELOG.md"
```

Record the performance results before tagging (D106): `node scripts/perf-record.mjs --release` runs the store benchmark three times in a release build and writes the entry into `docs/performance/results.json` as the release of the version just set (the commit it names is the one before the release commit, which changes only version numbers), and `--update-doc` refreshes the tables of `docs/08-performance.md`; commit both with the release. Run it on an otherwise idle machine. It is optional when the machine is busy; then say in the release notes that the release was not measured.

The organization does not let the workflow's token create releases, so the draft is created by hand; the workflow uploads into it. Then:

1. **Actions > Release** builds on macOS (one universal build; the app and the disk image are signed, notarized and stapled), Windows and Linux. Notarization is the slow part.
2. The draft "NoMailer v0.2.0" holds `NoMailer_0.2.0_universal.dmg`, the Windows installers (`NoMailer_0.2.0_x64-setup.exe`, `NoMailer_0.2.0_x64_en-US.msi`), the Linux packages (`nomailer_0.2.0_amd64.AppImage`, `.deb`, `.rpm`; lowercase, see D75), the update archives with their `.sig` files, and `latest.json`.
3. Open the disk image on a Mac: it must open without a Gatekeeper warning. Check that `latest.json` is among the assets. Paste the CHANGELOG section into the release notes, say that the Windows and Linux builds are previews, and publish.
4. Check the checksums and provenance (D99): `SHA256SUMS.txt` must be among the assets (the `checksums and provenance` job uploads it), and `gh attestation verify NoMailer_X.Y.Z_universal.dmg --repo vnappmob/nomailer` must pass on the downloaded disk image, as must `shasum -a 256 -c --ignore-missing SHA256SUMS.txt`. If the job failed, the release is still usable, but do not publish before it is re-run (re-running is safe: it replaces `SHA256SUMS.txt`).
5. Installed apps see the release as soon as it is published: they ask for `releases/latest/download/latest.json`, which ignores drafts.

If a build fails, delete the draft, fix the problem on `main`, move the tag (`git tag -f v0.2.0 && git push -f origin v0.2.0`) and create the draft again.

To check a downloaded macOS build:

```bash
spctl -a -vvv -t exec /Applications/NoMailer.app
spctl -a -vvv -t open --context context:primary-signature NoMailer_X.Y.Z_universal.dmg
xcrun stapler validate NoMailer_X.Y.Z_universal.dmg
```

### One-time setup: repository secrets

The workflow reads eight repository secrets (**Settings > Secrets and variables > Actions**). Without the Apple ones the macOS build still succeeds but is unsigned, and Gatekeeper blocks it.

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE` | Base64 of the Developer ID Application certificate with its private key, exported from Keychain Access as a `.p12` with a password (`base64 -i cert.p12 \| pbcopy`) |
| `APPLE_CERTIFICATE_PASSWORD` | The password set on export |
| `APPLE_SIGNING_IDENTITY` | The full certificate name, as `security find-identity -v -p codesigning` lists it |
| `APPLE_ID` | The Apple ID of the developer account |
| `APPLE_PASSWORD` | An app-specific password for that Apple ID, not the account password |
| `APPLE_TEAM_ID` | The ten-character team id |
| `TAURI_SIGNING_PRIVATE_KEY` | The content of the updater private key file |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Its password |

### Automatic update key

Installed apps verify every update with the public key in `apps/desktop/tauri.conf.json` (`plugins.updater.pubkey`). The key pair is not the Apple identity; it was made with `npx tauri signer generate`, and the private key and its password are kept outside the repository.

**Back up the private key and its password** (for example in a password manager). Without them no update can reach existing installs, and every user would have to install the next version by hand. Never commit them. Replacing the public key strands every installed copy, for the same reason.

### Windows signing (not set up)

The Windows installers are unsigned, so SmartScreen warns on the first install ("More info", then "Run anyway"). Updates are still verified with the updater key. A code-signing certificate is a P3 item (`docs/03-roadmap.md`). When there is one, Tauri signs during the build through `bundle.windows` in `tauri.conf.json` (`certificateThumbprint` for a certificate in the runner's store, or `signCommand` for a cloud signer), and the updater signatures are then made from the signed files.

### Website

The project website is the static site in `site/`, served by Cloudflare Workers static assets at <https://nomailer.vnappmob.com> and configured by `wrangler.jsonc`. Cloudflare's GitHub integration (Workers Builds) deploys it on every push to `main`; nothing for it runs in GitHub Actions apart from a build check in `ci.yml`, and no secret is needed. The one-time setup is done in the Cloudflare dashboard by the account that owns the domain: import the repository under **Workers & Pages**, with the Worker name from `wrangler.jsonc` and the default deploy command. How to work on the site is described in `site/`.

## AI-assisted contributions

AI coding agents are welcome as tools. The rules they must follow are in [AGENTS.md](AGENTS.md), and they apply equally to human contributors. The person submitting a change is responsible for it: review what the agent produced, verify it, and be able to explain it.

## Licensing of contributions

NoMailer is licensed under the [Apache License, Version 2.0](LICENSE). Unless you state otherwise, any contribution you intentionally submit for inclusion in the project is licensed under the same terms, as described in section 5 of the license, without any additional terms or conditions.

## Sign-off (Developer Certificate of Origin)

The project uses the [Developer Certificate of Origin](https://developercertificate.org/) (DCO), version 1.1, instead of a contributor licence agreement (decision D15). There is nothing to sign in advance. Instead, every commit in a pull request must carry a `Signed-off-by` line.

### What the sign-off means

By adding the line you certify the statements in the DCO text, in short:

- You wrote the contribution, or you have the right to submit it under the project's open-source licence; or
- It is based on, or was passed to you from, work that is covered by a compatible open-source licence, and you have the right to submit it with your changes; and
- You understand that the contribution and the sign-off, including your name and email address, are public and kept in the project history.

The DCO text above is authoritative; this list is a summary.

### How to sign off

Add `-s` when you commit:

```bash
git commit -s -m "docs(architecture): clarify sync conflict handling"
```

Git appends a line to the commit message using the name and email from your Git configuration:

```text
Signed-off-by: Your Name <you@example.com>
```

Use your real name. The email address becomes part of the public history, so use one you are willing to publish, for example a no-reply address provided by your Git host.

### Fixing a missing sign-off

- Last commit only: `git commit --amend -s --no-edit`
- Several commits on your branch: `git rebase --signoff <base-branch>`, then `git push --force-with-lease` to your own branch.

Rewriting history is acceptable on your own pull-request branch. Never do it on a shared branch.

### Enforcement

Pull requests with unsigned commits will not be merged. An automated check is not yet set up; until it is, maintainers check manually.

## Conduct

Be respectful and constructive. Assume good intent, keep discussion on the technical merits, and remember that the project is maintained by a small team with limited time.
