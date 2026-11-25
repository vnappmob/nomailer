# Changelog

All notable user-visible changes. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.1] - 2026-11-25

The first public release. macOS is the primary platform; the Windows and Linux builds are previews that have not been tested by the maintainers yet.

### Added

- **Mail accounts.** Add a JMAP account from an email address, or an IMAP or POP3 account with its SMTP server, found automatically where the provider publishes its settings or entered by hand. Several accounts in one window, with All Inboxes, Unread and Flagged across them.
- **Reading and writing mail.** A conversation view with sanitized HTML and remote images blocked until you allow them; compose, reply, reply all and forward with attachments, drafts, signatures, send later and an optional undo-send delay; delivery and read receipts.
- **Organizing mail.** Folders, flags with due dates and reminders, categories, muted conversations, move, delete and junk; local and server search; rules stored on the server and automatic replies.
- **Working offline.** Changes are queued and sent when the connection returns; new mail arrives through the server's push stream.
- **Calendar.** Day, week and month views, recurring events, reminders, meeting invitations with a scheduling assistant, room booking, and replies to invitations from the reading pane.
- **Contacts.** Address books, groups, contact photos, the organization's directory, and autocomplete while composing.
- **Sharing.** Mailboxes, calendars and address books shared by others, sharing your own, and sending on behalf of a shared mailbox's owner.
- **Moving from Outlook.** Import mail from Outlook PST files, and calendars and contacts from `.ics`, `.vcf` and CSV files; save, open and export `.eml`, `.mbox`, `.ics` and `.vcf` files.
- **Updates.** The app checks for a new release from Settings > About and installs it after verifying its signature.

[Unreleased]: https://github.com/vnappmob/nomailer/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/vnappmob/nomailer/releases/tag/v0.1.1
