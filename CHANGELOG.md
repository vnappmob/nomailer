# Changelog

All notable user-visible changes. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **Snooze and pin.** Snooze a message until later today, tomorrow, the weekend, next week or a time you choose: it moves to a Snoozed folder and comes back to the Inbox, unread, while nomailer is running. Pin a message or conversation to keep it at the top of its folder. Both are stored on the mail server, so they apply on every device.
- **Templates and quick text.** Save a message as a template, or write one in Settings > Templates, and insert it from the composer's Template button; quick text is a short piece of text inserted at the cursor from the Quick text menu (Ctrl or Cmd+J) or by typing its trigger and a space. They are kept on the server, so other devices and the web client have them, and can be exported and imported as `.eml` files.

## [0.1.3] - 2026-11-28

### Added

- **Calendar subscriptions.** Subscribe to a published calendar from a `webcal:` or `https:` address, from the Calendar module or Settings > Accounts. The calendar is read-only, refreshed in the background, and its address is kept in the system's secret store.

### Changed

- Selecting several messages shows the stack of the other selected messages above the last one, where it is easier to see.
- A message whose content is still downloading keeps the reading pane's full height and shows a loading indicator when it takes more than a moment.

### Fixed

- If nomailer cannot open its data at start, it says why instead of closing; data from a newer version offers to download the latest release.
- The frame of the selected row in the message list is no longer cut by the lines between rows.

## [0.1.2] - 2026-11-28

### Added

- **Favourites and Search folders across accounts.** The folder pane lists the Favourites and Search folders of every account together; selecting an account in the rail narrows them to that account.
- **Read-state filter.** The Filter menu in the message list header shows all, unread or read messages of the current folder.
- **Background downloads.** Message bodies of recent mail are downloaded in the background within a per-account window and storage limit, older bodies are evicted first, and the work pauses on Low Power Mode and metered networks on macOS.
- **Repairing account settings.** Settings > Accounts compares an account's settings with those its address publishes and offers to apply them.
- **Selecting several messages** shows the last selected message with the others stacked below it.

### Fixed

- Clicking a new-mail notification opens that message.
- Deleting the open message selects the next one.
- Moving through the list with the arrow keys no longer loads every message passed over, and the mouse hover no longer sticks while the keys move the selection.
- Accounts can be reordered by dragging, in Settings and in the rail, and folders can be moved by dragging.
- Very long recipient lists are collapsed, with a control to show them all.
- An attachment opened from a message comes to the front.
- Switching between accounts in the rail no longer selects Mail on the way.
- POP3 accounts keep their "leave messages on the server" setting when repaired.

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

[Unreleased]: https://github.com/vnappmob/nomailer/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/vnappmob/nomailer/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/vnappmob/nomailer/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/vnappmob/nomailer/releases/tag/v0.1.1
