---
title: FAQ
description: Short answers to common questions.
sidebar:
  order: 6
---

## Is NoMailer free?

Yes. It is open source under the [Apache License 2.0](https://github.com/vnappmob/nomailer/blob/main/LICENSE), with no paid tier and no account to create.

## Which mail servers does it work with?

Any server that offers JMAP, IMAP or POP3, with SMTP for sending on IMAP and POP3 accounts. JMAP gives the most: mail, calendars and contacts from one account, push, server-side rules and automatic replies. See [Adding accounts](/docs/accounts/).

## Does it work with Gmail, iCloud Mail or Microsoft 365?

Over IMAP, with an app password. For Gmail and iCloud Mail, NoMailer asks for one and links to the provider's instructions; see [Gmail and iCloud Mail](/docs/accounts/#gmail-and-icloud-mail). Gmail labels are understood: a message with several labels is shown once ([Gmail labels](/docs/accounts/#gmail-labels)). For other providers, it works if the provider lets you create an app password. Signing in with OAuth is not supported yet, and the Exchange protocols (MAPI, EWS, ActiveSync) are out of scope.

## Do I need a JMAP server for calendars and contacts?

No. JMAP accounts bring calendars and contacts with them. For a mail account whose server has none, you can add a CalDAV and CardDAV account found from your email address, in the desktop app ([Calendars and contacts from a CalDAV and CardDAV server](/docs/accounts/#calendars-and-contacts-from-a-caldav-and-carddav-server)). You can also subscribe to a published calendar from a `webcal:` or `https:` address (read-only).

## Do my rules run when NoMailer is closed?

On JMAP accounts, and on IMAP accounts whose server offers ManageSieve, yes: the rules run on the server. On IMAP servers that keep no rules, such as iCloud Mail, and on POP accounts, rules run on this computer while NoMailer is open; mail that arrived meanwhile is sorted the next time it opens. See [Rules](/docs/accounts/#rules).

## Is NoMailer a mail server?

No. It is a client only. It works well with [Stalwart](https://stalw.art), which serves the same mailbox over JMAP, IMAP and POP3, so another client and NoMailer can run side by side during a switch.

## Does it work offline?

Yes. Everything you see is read from a copy on your computer. Changes you make offline (sending, moving, flagging, deleting, editing events) wait in a queue and are sent when the connection returns. How far back message contents are kept, and how much space they may take, is set per account ([Offline mail](/docs/accounts/#offline-mail)).

## Which platforms are supported?

macOS is the main platform. Windows and Linux builds are previews: the same app, with much less use behind it. The repository also contains a web client with a [guide to hosting it](https://github.com/vnappmob/nomailer/blob/main/docs/07-deploying-the-web-client.md) beside a JMAP server; it has not been tried in a production deployment yet. Mobile apps are on the [roadmap](https://github.com/vnappmob/nomailer/blob/main/docs/03-roadmap.md).

## Is the interface translated?

Not yet: the interface is in English.

## Where do I report a bug or ask for a feature?

On [GitHub Issues](https://github.com/vnappmob/nomailer/issues). A problem report helps: **Report a problem…** in the More menu shows you everything in it before anything is sent, and can save it to a file to attach to an issue. If your administrator set a support contact in Settings → Diagnostics, the report goes there instead, and only when you press Send. Security issues: follow [SECURITY.md](https://github.com/vnappmob/nomailer/blob/main/SECURITY.md) instead of opening a public issue.

## How do I contribute?

Read [CONTRIBUTING.md](https://github.com/vnappmob/nomailer/blob/main/CONTRIBUTING.md). Every commit needs a `Signed-off-by` line (Developer Certificate of Origin).
