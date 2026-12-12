---
title: Getting started
description: Install NoMailer and add your first account.
sidebar:
  order: 1
---

NoMailer is an open-source client for mail, calendar and contacts. It is built on JMAP, reaches IMAP and POP3 servers too, and uses a plain three-pane layout: folders on the left, the message list, the reading pane on the right. It is a self-hostable, open-standards alternative to Exchange-based mail and calendaring.

## 1. Install

Download the installer for your system from the [home page](/) or the [latest release](https://github.com/vnappmob/nomailer/releases/latest).

| System | File | Notes |
| --- | --- | --- |
| macOS | `.dmg` | Signed and notarized by Apple, so it opens without warnings. Drag NoMailer to Applications. |
| Windows (preview) | `-setup.exe` or `.msi` | Not code-signed: if SmartScreen appears, click **More info → Run anyway** ([why](/docs/code-signing/)). |
| Linux (preview) | `.AppImage` | Make it executable first: `chmod +x nomailer_*.AppImage`, then run it. |

macOS is the platform NoMailer is built and tested on every day. The Windows and Linux builds are previews: they are made from the same code, but have had far less use. Please [report problems](https://github.com/vnappmob/nomailer/issues) you find on them.

## 2. Add an account

The first time you open the app, it asks for an account. Type your email address and password: NoMailer looks for your server and shows what it found before it sends the password anywhere. If it can't find the server, enter the settings by hand. Details: [Adding accounts](/docs/accounts/).

## 3. Use it

- Mail, Calendar and Contacts are on the rail at the left (<kbd>Cmd</kbd>+<kbd>1</kbd>, <kbd>2</kbd>, <kbd>3</kbd> on macOS; <kbd>Ctrl</kbd> elsewhere), with a button for each of your accounts below Mail.
- Add more accounts from Settings → Accounts. **All Inboxes**, **Unread** and **Flagged** at the top of the folder pane show the mail of all of them together.
- **Sync** next to New message (or <kbd>F9</kbd>) brings every account up to date and sends the Outbox; new mail also arrives on its own.
- **My Day** (<kbd>Shift</kbd>+<kbd>Cmd</kbd>+<kbd>Y</kbd>) shows the day's agenda and a small month beside your mail; resting the pointer on the My Day button or the rail's Calendar button shows it for a moment without turning it on.
- Something not working? **Report a problem…** in the More menu shows what would be sent and sends it only when you press Send ([Privacy](/docs/privacy/#problem-reports)).
- Everything you see is read from a copy on your computer, so the app opens fast and keeps working without a connection. Changes you make offline are sent when you're back online.
- The menu bar icon (the notification area on Windows, the system tray on Linux) shows unread mail and today's meetings, and keeps NoMailer syncing after you close the window; quit from its menu or with <kbd>Cmd</kbd>+<kbd>Q</kbd>.
- The keyboard shortcuts are the ones business users already know: [Keyboard shortcuts](/docs/shortcuts/).
- Moving over from another client, or with old mail in PST files? See [Migrating to NoMailer](/docs/migrating/).

## Updates

Settings → About NoMailer has **Check for updates**. Updates are signed; the app refuses one that isn't ([Code signing](/docs/code-signing/)).
