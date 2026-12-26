<p align="center">
  <img src="apps/desktop/icons/128x128@2x.png" alt="NoMailer icon" width="128" height="128">
</p>

<h1 align="center">NoMailer</h1>

<p align="center">
  An open-source, offline-first client for mail, calendar and contacts, built on JMAP with IMAP and POP3:<br>
  a self-hostable, open-standards alternative to Exchange-based mail and calendaring.
</p>

<p align="center">
  <a href="https://github.com/vnappmob/nomailer/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/vnappmob/nomailer"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <img alt="Platforms: macOS, Windows preview, Linux preview" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20(preview)%20%7C%20Linux%20(preview)-lightgrey">
</p>

<p align="center">
  <img src="docs/images/mail-light.png" alt="The mail module: folder pane, message list and reading pane" width="900">
</p>

> **Status: release 0.1.38. macOS is the supported platform; the Windows and Linux builds are previews: the Windows build has had light use on one computer, the Linux build has not been tested.** The mail MVP and most of the migration and familiar-workflow items are built, and the calendar, contacts, IMAP, POP3 and web client are well under way. The first public release was 0.1.1 (D54). See the [roadmap](docs/03-roadmap.md) for the status of each item; dates are targets and will change. Screenshots on this page show the UI with synthetic data.

## 📸 Screenshots

<table>
  <tr>
    <td><img src="docs/images/mail-dark.png" alt="The mail module in the dark theme"></td>
    <td><img src="docs/images/calendar-light.png" alt="The calendar module in the work week view"></td>
  </tr>
  <tr>
    <td align="center">Mail, dark theme</td>
    <td align="center">Calendar, work week</td>
  </tr>
</table>

## ✨ Features

### ✉️ Mail

- Conversation view, local and server search, rules, automatic replies, signatures, templates and quick text, categories, follow-up flags, snooze, pin and mute.
- Compose in HTML or plain text with an Outlook-style formatting toolbar, paste options, tables, find and replace, @mentions and a sensitivity label; replies and forwards keep the original in the body; send later with an undo delay, delivery and read receipts, forward as attachment, attachment preview.
- Read Word, Excel and PowerPoint attachments in a window of NoMailer, without another program (built, not in a release yet).
- Links that look suspicious ask before they open; a link's real address shows when you point at it.
- Shared mailboxes and sending on behalf of their owner, the organization's directory in autocomplete, mailbox quota, Unsubscribe for mailing-list mail.
- Unified Inboxes, Unread and Flagged across accounts; message lists and recent bodies are kept on this computer, so the app works offline and queues changes until the server is reachable.
- An icon in the menu bar (or the notification area and system tray) with unread mail, today's meetings and quick commands; NoMailer keeps syncing and notifying after its window is closed.
- Report a problem: describe it, see the report, and send it by mail to a support contact that you or your administrator set in Settings; nothing is sent without Send.

### 📅 Calendar

- Day, work week, week and month views, recurring events, time zones, reminders, attachments on events, room and resource booking.
- Meeting invitations, updates and cancellations sent through the server, with a scheduling assistant for free/busy; invitations in the reading pane can be answered or countered with a new time.
- Shared calendars, and read-only subscriptions to published iCalendar addresses.
- Create, move, resize and copy events by dragging in the time grid, and right-click menus for events.
- The calendar from Mail: an optional My Day pane beside the reading pane, shown over the content for a moment when you rest the pointer on the My Day button or the Calendar button.

### 👥 Contacts

- Address books, groups, contact photos, the organization's directory and distribution lists, recipient autocomplete and a "Select recipients" dialog.

### 🔌 Accounts and protocols

- **JMAP** for mail, calendars and contacts, with the server found from an email address and updates pushed from the server.
- **IMAP + SMTP** and **POP3 + SMTP**, found through SRV records or an autoconfig file, with server-side rules through ManageSieve; Gmail accounts show each message once whatever its labels.
- **CalDAV and CardDAV** as accounts of their own or paired with a mail account.
- Several accounts, shared mailboxes and calendars of other users as linked accounts, and changing an account's server settings in place.
- Microsoft 365 and Outlook.com sign-in through the browser is built but not offered until a client id is registered.

### 📦 Moving to NoMailer

- Import mail from PST data files, as Outlook writes them, and calendars and contacts from PST, `.ics`, `.vcf` and CSV files.
- Copy a mail folder from one of your accounts into another; open and save `.eml` files; export contacts, calendars and mail folders.
- See [Moving to NoMailer](docs/04-moving-from-outlook.md).

### 🔒 Privacy and security

- Your server, your data: NoMailer is a client only and works with a server that you or an operator run, such as [Stalwart](https://stalw.art).
- HTML mail is sanitized and shown in a sandboxed frame; remote images are blocked until you allow them.
- Passwords and tokens are kept only in the operating system's secret store, never in the local database or in logs.

### 🌐 Web client

- The same Rust core compiled to WebAssembly: read, search, change and send mail, with the Settings pages it can back, including automatic replies and rules. Hosting: [Deploying the web client](docs/07-deploying-the-web-client.md).

### 🚧 Not done yet

- A tested Windows build, Linux packages beyond the preview, and mobile apps.
- Invitation round trips tested with Outlook and Google Calendar.
- IMAP and POP3 are younger than JMAP; see the roadmap for what each phase still lists.
- Exchange protocols (MAPI, EWS, ActiveSync) are out of scope.

## ⬇️ Download

Installers for macOS (universal, signed and notarized), Windows and Linux are on the [releases page](https://github.com/vnappmob/nomailer/releases/latest) and on the project website, <https://nomailer.vnappmob.com>. The app updates itself from Settings > About. The Windows installer is not signed, so SmartScreen warns on the first install ("More info", then "Run anyway"); on Linux the app keeps passwords in the Secret Service (GNOME Keyring or KWallet), which must be running. What changed in each release is in [CHANGELOG.md](CHANGELOG.md).

### Verify your download

NoMailer is published only on the [releases page](https://github.com/vnappmob/nomailer/releases) of this repository and on the project website. A copy from anywhere else is not the project's; do not install it.

Every release carries a `SHA256SUMS.txt` and a build provenance attestation for each installer. Download the installer and `SHA256SUMS.txt` into the same folder, then check them.

Checksum on macOS and Linux (other installers in the folder are reported as missing; `--ignore-missing` hides that):

```bash
shasum -a 256 -c --ignore-missing SHA256SUMS.txt
```

Checksum on Windows (PowerShell; compare the output with the line for your file):

```powershell
Get-FileHash .\NoMailer_X.Y.Z_x64-setup.exe -Algorithm SHA256
```

Provenance, with the [GitHub CLI](https://cli.github.com), on any system; it proves the file was built by this repository's release workflow:

```bash
gh attestation verify <file> --repo vnappmob/nomailer
```

On macOS, the app and disk image are signed with an Apple Developer ID and notarized; `spctl -a -vv /Applications/NoMailer.app` and `codesign -dv --verbose=2 /Applications/NoMailer.app` show the signing identity. The Windows and Linux builds are unsigned previews, so the checksum and the attestation are the way to check them. More in [SECURITY.md](SECURITY.md).

## 🛠️ Build and run

Requirements: the stable Rust toolchain with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` requests both), Node.js with npm, and on macOS the Xcode command line tools. macOS is the supported platform; Windows and Linux build as previews (on Linux with the WebKitGTK 4.1, D-Bus and OpenSSL development packages; the packages the release workflow installs are in `.github/workflows/release.yml`).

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

`scripts/build-bundle.sh` builds an unsigned macOS app bundle and disk image in `target/bundle`; macOS blocks its first launch, so right-click the app, choose Open, and confirm. Signed releases are built by the release workflow on GitHub (maintainers only; see "Releasing" in [CONTRIBUTING.md](CONTRIBUTING.md)).

The commands in full, including the opt-in tests against a test server, are in [AGENTS.md](AGENTS.md#commands); the rules for contributors are in [CONTRIBUTING.md](CONTRIBUTING.md).

### 🧱 Technology

| Layer | Choice |
|---|---|
| Core | Rust |
| Desktop shell | Tauri 2 |
| UI | Svelte + TypeScript |
| Local storage | SQLite + FTS5 |
| Web client | The same core, compiled to WebAssembly |
| Reference server | [Stalwart](https://stalw.art) |

## 🎯 Goals

- **Open standards.** JMAP first, with IMAP and POP3; JSCalendar, JSContact, iCalendar, vCard and Sieve instead of private formats.
- **Your server, your data.** A client only, for a server you host yourself.
- **Nothing is lost.** Import mail, calendars and contacts from PST data files, `.ics`, `.vcf` and CSV files.
- **Familiar workflows.** Three-pane layout, familiar keyboard shortcuts, drag and drop, separate compose windows, signatures and rules.
- **It is fast.** Offline-first: the UI reads from a local store and syncs in the background.
- **One core, several shells.** A shared Rust core powers the desktop app and the web client, and later mobile.

## 🗺️ Roadmap

| Phase | Scope | Target end |
|---|---|---|
| P0 | Foundations and technical spikes | 2026-12-06 |
| P1 | JMAP mail MVP on macOS | 2026-12-20 |
| P2 | Migration and familiar workflows | 2027-01-10 |
| P3 | Calendar, contacts and Windows | 2027-02-07 |
| P4 | Web client and **1.0** | 2027-02-28 |
| P5 | IMAP + SMTP adapter | 2027-08-22 |
| P6 | Basic POP3 | 2027-09-05 |
| P7 | Mobile | Late 2027 |

IMAP + SMTP, POP3, CalDAV and CardDAV were started early (D33, D34, D83) and continue in P5 and P6. See the [full roadmap](docs/03-roadmap.md) for deliverables and exit criteria.

## 📚 Documentation

- [Vision and scope](docs/01-vision-and-scope.md)
- [Architecture](docs/02-architecture.md)
- [Roadmap](docs/03-roadmap.md)
- [Moving to NoMailer](docs/04-moving-from-outlook.md)
- [Risks and decisions](docs/05-risks-and-decisions.md)
- [Design system](docs/06-design-system.md)
- [Deploying the web client](docs/07-deploying-the-web-client.md)
- [Performance](docs/08-performance.md): measured results on a synthetic 50,000-message mailbox, across releases

## 🤝 Contributing

Bug reports, feedback and code contributions are welcome. Contributions require a `Signed-off-by` line on every commit (Developer Certificate of Origin); see [CONTRIBUTING.md](CONTRIBUTING.md). To report a security issue, see [SECURITY.md](SECURITY.md).

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).

Microsoft, Outlook, Exchange, Microsoft 365 and Windows are trademarks of the Microsoft group of companies. Apple, Mac and macOS are trademarks of Apple Inc., registered in the U.S. and other countries and regions. Gmail is a trademark of Google LLC. Other names are trademarks of their respective owners. NoMailer is an independent project and is not affiliated with, sponsored or endorsed by any of them.
