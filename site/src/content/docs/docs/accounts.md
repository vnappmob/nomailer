---
title: Adding accounts
description: JMAP from an email address, or IMAP and POP3 with SMTP.
sidebar:
  order: 2
---

NoMailer works with three kinds of mail server. You can add several accounts and mix them.

| Protocol | What you get |
| --- | --- |
| **JMAP** | Mail, calendars and contacts from one account, changes pushed by the server, server-side rules and automatic replies, sharing, send later held by the server. The best fit. |
| **IMAP + SMTP** | Mail on the server, with folders and flags kept in step with other clients. |
| **POP3 + SMTP** | Mail downloaded to your computer. Folders and flags exist only in NoMailer; messages can be left on the server. |

## Finding the server

Type your email address and password. Before anything is sent, NoMailer looks for your server, asking only your mail domain and its own mail hosts:

1. A JMAP server, through the domain's `_jmap._tcp` DNS record or a `/.well-known/jmap` address.
2. IMAP and submission servers, through the domain's DNS records.
3. An autoconfig file published by the domain or by its mail host.

The app shows the server it found, how it was found and how the connection is encrypted, and asks you to connect. Only then is the password sent, and only over an encrypted connection.

NoMailer does not ask a central database of providers which domain you're setting up.

## Gmail and iCloud Mail

Gmail and iCloud Mail are found from your address like any other IMAP account, but they do not accept your Google or Apple account password from a mail app. Create an **app password** in your account's security settings and type it instead; NoMailer asks for one and links to the provider's instructions when it recognises their servers. An app password needs 2-Step Verification (Google) or two-factor authentication (Apple). Work and school Google accounts may not offer app passwords. If you later change your account password, the app password stops working: create a new one and enter it in Settings → Accounts.

## Entering the settings by hand

If nothing is found, or you prefer, choose the protocol and enter the server names, ports and security yourself. Your mail provider's help pages list them. For IMAP the usual ports are 993 (TLS); for POP3, 995 (TLS); for SMTP submission, 465 (TLS) or 587 (STARTTLS).

## Changing an account later

Settings → Accounts lets you rename an account, change its password, or change its server settings in place. When the new settings reach the same mailbox, NoMailer only reconnects; nothing is downloaded again.

If a server refuses your password and explains why, its words are shown under the error as "Server says".

## Mailbox space

When the server reports how much space the mailbox has (JMAP, and IMAP servers that offer quotas; a POP account asks the IMAP server on the same host), a thin bar under the account name shows the space used, orange above 80% and red above 99%. Hover over it for the figures. To hide it, right-click the account and clear **Show mailbox space**, or use Account details → General.

## Not supported yet

- Sign-in with OAuth (Gmail and Microsoft 365 "Sign in with…"). If your provider allows app passwords, use one (see [Gmail and iCloud Mail](#gmail-and-icloud-mail)).
- Exchange protocols (MAPI, EWS, ActiveSync). These are out of scope.
- CalDAV and CardDAV. Calendars and contacts come from JMAP accounts.
