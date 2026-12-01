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

## Entering the settings by hand

If nothing is found, or you prefer, choose the protocol and enter the server names, ports and security yourself. Your mail provider's help pages list them. For IMAP the usual ports are 993 (TLS); for POP3, 995 (TLS); for SMTP submission, 465 (TLS) or 587 (STARTTLS).

## Changing an account later

Settings → Accounts lets you rename an account, change its password, or change its server settings in place. When the new settings reach the same mailbox, NoMailer only reconnects; nothing is downloaded again.

## Not supported yet

- Sign-in with OAuth (Gmail and Microsoft 365 "Sign in with…"). If your provider allows app passwords, use one.
- Exchange protocols (MAPI, EWS, ActiveSync). These are out of scope.
- CalDAV and CardDAV. Calendars and contacts come from JMAP accounts.
