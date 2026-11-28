# nomailer

An open-source, cross-platform client for mail, calendar and contacts. JMAP-first, with IMAP and POP3 support planned, and designed to feel familiar to people coming from Outlook.

> **Status: first public release, 0.1.1 (D54). macOS is the supported platform; the Windows and Linux builds are previews that the maintainers have not tested.** The desktop app can add a JMAP account from an email address, read mail in a conversation view, compose, reply, forward and send it with drafts and attachments, mark it read or flagged, move or delete it, and search it locally and on the server. It updates from the server's push stream, supports several accounts and notifications, and queues changes while offline. Early versions of several P2 items exist: shortcuts, context menu and drag and drop, signatures, rules stored as Sieve, automatic replies, a log with an exportable problem report, and mail import from Outlook PST files. Calendars and contacts sync into the local store; the desktop app has a Contacts module (address books, groups, create, edit, delete), a contact card for a message sender and recipient autocomplete in the composer; an early Calendar module shows day, week and month views, edits events including recurring ones, sends meeting invitations, updates and cancellations with a scheduling assistant for free/busy, and shows invitations in the reading pane, where answers and proposals of a new time are sent to the organizer. Published calendars (`webcal:` or `https:` addresses) can be subscribed to read-only, as accounts without mail. Not yet done: calendar and contact import from PST, a tested Windows build, contact import from vCard and CSV, invitation round trips tested with Outlook and Google Calendar, and, in the web client, Settings, automatic replies and rules. See the [roadmap](docs/03-roadmap.md) for the status of each item. Dates are targets and will change.

## Download

Installers for macOS (universal, signed and notarized), Windows and Linux are on the [releases page](https://github.com/vnappmob/nomailer/releases/latest) and on the project website, <https://nomailer.vnappmob.com>. The app updates itself from Settings > About. The Windows installer is not signed, so SmartScreen warns on the first install ("More info", then "Run anyway"); on Linux the app keeps passwords in the Secret Service (GNOME Keyring or KWallet), which must be running. What changed in each release is in [CHANGELOG.md](CHANGELOG.md).

## Build and run

Requirements: the stable Rust toolchain with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` requests both), Node.js with npm, and on macOS the Xcode command line tools. The desktop app is the only shell so far. macOS is the supported platform; Windows and Linux build as previews (on Linux with the WebKitGTK 4.1, D-Bus and OpenSSL development packages; the packages the release workflow installs are in `.github/workflows/release.yml`).

```bash
scripts/ci.sh --fast
```

runs formatting, lints, tests and the invariant checks without the desktop shell build; `scripts/ci.sh` is the full local check. To build and start the desktop app against a throw-away data directory, so that it cannot touch real accounts:

```bash
NOMAILER_DATA_DIR="$(mktemp -d)" scripts/run-desktop.sh
```

To work on the desktop app with automatic rebuilds (after `npm ci` and `npm --prefix ui ci`, once; `pnpm tauri dev` works as well):

```bash
NOMAILER_DATA_DIR="$(mktemp -d)" npm run tauri dev
```

The commands in full, including the opt-in tests against a test server, are in [AGENTS.md](AGENTS.md#commands); the rules for contributors are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Goals

- **Nothing is lost.** Import mail, calendars and contacts from Outlook PST files.
- **It feels familiar.** Three-pane layout, Outlook-style shortcuts, drag and drop, separate compose windows, signatures and rules.
- **It is fast.** Offline-first: the UI reads from a local store and syncs in the background.
- **One core, several shells.** A shared Rust core powers the desktop app and the web client, and later mobile.

## Planned features for 1.0

| Area | Features |
|---|---|
| Mail | JMAP accounts, HTML compose, attachments, drafts, search, conversation view, server-side rules, vacation responses, send later, delivery and read receipts, categories and follow-up flags, muted conversations, forward as attachment, attachment preview, quota, shared mailboxes and delegation |
| Calendar | Day, week and month views, recurrence, time zones, reminders, meeting invitations, room and resource booking, Show as and Private, attachments on events, a chosen first day of the week, shared calendars and delegation |
| Contacts | Address books, groups, contact photos, the organization's directory and distribution lists, autocomplete while composing |
| Migration | PST import, `.ics`, `.vcf` and CSV import |
| Platforms | macOS, Windows, web |

IMAP + SMTP, CalDAV and CardDAV, POP3, Linux packages and mobile apps are planned after 1.0. Exchange protocols (MAPI, EWS, ActiveSync) are out of scope.

## Building an app bundle (macOS)

`scripts/build-bundle.sh` builds the UI and a release binary and assembles `target/bundle/nomailer.app` and `target/bundle/nomailer.dmg`. The bundle is unsigned and not notarized, so macOS blocks the first launch: right-click the app, choose Open, and confirm. Signed releases for all three systems are built by the release workflow on GitHub (maintainers only; see "Releasing" in `CONTRIBUTING.md`). The bundle carries `THIRD-PARTY-NOTICES.txt` in `Contents/Resources`, generated by `scripts/third-party-notices.mjs`; Help > Open-source Licences opens it.

## Technology

| Layer | Choice |
|---|---|
| Core | Rust |
| Desktop shell | Tauri 2 |
| UI | Svelte + TypeScript |
| Local storage | SQLite + FTS5 |
| Web client | The same core, compiled to WebAssembly |
| Reference server | [Stalwart](https://stalw.art) |

## Roadmap

| Phase | Scope | Target |
|---|---|---|
| P0 | Foundations and technical spikes | December 2026 |
| P1 | JMAP mail MVP on macOS | February 2027 |
| P2 | Outlook migration and familiarity | April 2027 |
| P3 | Calendar, contacts and Windows | May 2027 |
| P4 | Web client and **1.0** | February 2027 |
| P5 | IMAP + SMTP adapter | August 2027 |
| P6 | Basic POP3 | September 2027 |
| P7 | Mobile | Late 2027 |

See the [full roadmap](docs/03-roadmap.md) for deliverables and exit criteria.

## Documentation

- [Vision and scope](docs/01-vision-and-scope.md)
- [Architecture](docs/02-architecture.md)
- [Roadmap](docs/03-roadmap.md)
- [Moving from Outlook](docs/04-moving-from-outlook.md)
- [Risks and decisions](docs/05-risks-and-decisions.md)
- [Design system](docs/06-design-system.md)
- [Deploying the web client](docs/07-deploying-the-web-client.md)

## Contributing

The project has published its first release and continues with the roadmap (D22, D54). Bug reports, feedback and code contributions are welcome. Contributions require a `Signed-off-by` line on every commit (Developer Certificate of Origin); see [CONTRIBUTING.md](CONTRIBUTING.md). To report a security issue, see [SECURITY.md](SECURITY.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE).

Outlook is a trademark of Microsoft Corporation. nomailer is not affiliated with or endorsed by Microsoft.
