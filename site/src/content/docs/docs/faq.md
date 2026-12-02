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

Over IMAP, with an app password. For Gmail and iCloud Mail, NoMailer asks for one and links to the provider's instructions; see [Gmail and iCloud Mail](/docs/accounts/#gmail-and-icloud-mail). For other providers, it works if the provider lets you create an app password. Signing in with OAuth is not supported yet, and the Exchange protocols (MAPI, EWS, ActiveSync) are out of scope.

## Do I need a JMAP server for calendars and contacts?

Today, yes: calendars and contacts sync with JMAP accounts. CalDAV and CardDAV are planned.

## Is NoMailer a mail server?

No. It is a client only. It works well with [Stalwart](https://stalw.art), which serves the same mailbox over JMAP, IMAP and POP3, so another client and NoMailer can run side by side during a switch.

## Does it work offline?

Yes. Everything you see is read from a copy on your computer. Changes you make offline (sending, moving, flagging, deleting, editing events) wait in a queue and are sent when the connection returns.

## Which platforms are supported?

macOS is the main platform. Windows and Linux builds are previews: the same app, with much less use behind it. A web client and mobile apps are on the [roadmap](https://github.com/vnappmob/nomailer/blob/main/docs/03-roadmap.md).

## Is the interface translated?

Not yet: the interface is in English.

## Where do I report a bug or ask for a feature?

On [GitHub Issues](https://github.com/vnappmob/nomailer/issues). A problem report (Settings → Diagnostics) helps; you see everything in it before saving. Security issues: follow [SECURITY.md](https://github.com/vnappmob/nomailer/blob/main/SECURITY.md) instead of opening a public issue.

## How do I contribute?

Read [CONTRIBUTING.md](https://github.com/vnappmob/nomailer/blob/main/CONTRIBUTING.md). Every commit needs a `Signed-off-by` line (Developer Certificate of Origin).
