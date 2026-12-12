---
title: Adding accounts
description: JMAP from an email address, or IMAP and POP3 with SMTP.
sidebar:
  order: 2
---

NoMailer works with three kinds of mail server, and with CalDAV and CardDAV servers for calendars and contacts. You can add several accounts and mix them.

| Protocol | What you get |
| --- | --- |
| **JMAP** | Mail, calendars and contacts from one account, changes pushed by the server, server-side rules and automatic replies, sharing, send later held by the server. The best fit. |
| **IMAP + SMTP** | Mail on the server, with folders and flags kept in step with other clients. Rules on the server where it offers them, otherwise on this computer ([Rules](#rules)). Gmail labels are understood ([Gmail labels](#gmail-labels)). |
| **POP3 + SMTP** | Mail downloaded to your computer. Your own folders and flags exist only in NoMailer; messages can be left on the server. Rules run as mail is downloaded. |
| **CalDAV + CardDAV** | Calendars and contacts for a mail account whose server has none ([Calendars and contacts from a CalDAV and CardDAV server](#calendars-and-contacts-from-a-caldav-and-carddav-server)). |

All your accounts appear in one folder pane. **All Inboxes**, **Unread** and **Flagged** at the top list the mail of every account together, each message marked with the colour of its account; the rail on the left narrows the pane to one account.

## Finding the server

Type your email address and password. Before anything is sent, NoMailer looks for your server, asking only your mail domain and its own mail hosts:

1. A JMAP server, through the domain's `_jmap._tcp` DNS record or a `/.well-known/jmap` address.
2. IMAP and submission servers, through the domain's DNS records.
3. An autoconfig file published by the domain or by its mail host.

The app shows the server it found, how it was found and how the connection is encrypted, and asks you to connect. Only then is the password sent, and only over an encrypted connection.

NoMailer does not ask a central database of providers which domain you're setting up.

## Gmail and iCloud Mail

Gmail and iCloud Mail are found from your address like any other IMAP account, but they do not accept your Google or Apple account password from a mail app. Create an **app password** in your account's security settings and type it instead; NoMailer asks for one and links to the provider's instructions when it recognises their servers. An app password needs 2-Step Verification (Google) or two-factor authentication (Apple). Work and school Google accounts may not offer app passwords. If you later change your account password, the app password stops working: create a new one and enter it in Settings → Accounts.

## Gmail labels

Gmail keeps one copy of a message and shows it under each of its labels. NoMailer does the same for a Gmail account added over IMAP: each message is stored once and shown in every folder of its labels, so it is counted once in Unread, Flagged and search. Moving a message between those folders changes its labels, and **Archive** removes it from the Inbox.

## Entering the settings by hand

If nothing is found, or you prefer, choose the protocol and enter the server names, ports and security yourself. Your mail provider's help pages list them. For IMAP the usual ports are 993 (TLS); for POP3, 995 (TLS); for SMTP submission, 465 (TLS) or 587 (STARTTLS).

## Changing an account later

Settings → Accounts lets you rename an account, change its password, or change its server settings in place. When the new settings reach the same mailbox, NoMailer only reconnects; nothing is downloaded again.

If a server refuses your password and explains why, its words are shown under the error as "Server says".

## Rules

Settings → Rules works for every kind of account. Where the rules run depends on what the server offers:

| Account | Where the rules run |
| --- | --- |
| JMAP | On the server, so they apply while NoMailer is closed. |
| IMAP, server with ManageSieve (port 4190) | On the server, in step with webmail: rules made in webmail such as Roundcube show up in NoMailer by name, and the other way round. Webmail rules NoMailer cannot edit, such as forwarding, are kept exactly as they are and can be opened read-only. |
| IMAP, server that keeps no rules (for example iCloud Mail) | On this computer, on new mail in the Inbox while NoMailer is open; mail that arrived while it was closed is sorted the next time it opens. What a rule does is made on the server, so your phone and webmail see the result. |
| POP3 | On this computer, while mail is downloaded, so a message lands in its folder before it shows in the Inbox. If webmail filters on the server move mail out of the Inbox, where POP cannot reach it, the Rules page lists them. |

**Run now…** on the Rules page runs chosen rules on mail already in a folder.

## Folders on a POP account

You can create, rename, move and delete your own folders on a POP account. They are kept on this computer only. Deleting a folder for good, or emptying Deleted Items, also deletes the copies left on the mail server.

## Offline mail

Account details → General sets how far back message contents are kept on this computer, and a storage limit; older contents are removed first when the limit is reached. The message lists of all folders, and recent message contents, are downloaded in the background. On macOS this pauses in Low Power Mode and on networks marked as metered. A message whose content is not on this computer shows a notice and is downloaded when you open it online.

## Mailbox space

When the server reports how much space the mailbox has (JMAP, and IMAP servers that offer quotas; a POP account asks the IMAP server on the same host), a small ring at the end of the account's heading shows the space used, orange above 80% and red above 99%. Point at it, or reach it with Tab, for the figures. To hide it, right-click the account and clear **Show mailbox space**, or use Account details → General.

## Moving to another server

If your mailbox moves, or you switch protocol (for example from POP3 to the same mailbox over IMAP or JMAP), change the server settings in Account details. When the new settings reach a different mailbox, NoMailer says so and asks before switching. It then rebuilds its copy from the new server; changes waiting to be sent are kept and made on the new server where the message is found again, or reported as not made. Mail a POP account kept only on this computer appears under **On this computer** and can be uploaded to the new server.

## Hiding an account from the folder pane

Right-click an account's heading and choose **Hide from folder pane** to remove it from the pane without removing the account: it still syncs, still counts in All Inboxes and keeps its icon on the rail. Show it again from the pane's right-click menu, from its rail icon's menu, or in Settings → Accounts → General. Clicking an account's name opens its Inbox; only the arrow beside the name collapses and expands it. Right-click an account for Expand all folders and Collapse all folders.

## Calendars and contacts from a CalDAV and CardDAV server

For a mail account whose server brings no calendars or contacts, Settings → Add account → **Calendars and contacts** finds the server from your email address, or takes its address and your user name. After you add a mail account like that, NoMailer also looks for them on your provider's servers, without sending your password, and offers to add them with the same password.

- The account is read-write. Where the server handles invitations, it sends them; otherwise NoMailer sends them as email from the mail account the calendars belong to.
- Pair or unpair it with a mail account at any time in its General tab. A paired account shows its calendars and contacts under the mail account and takes its colour.
- If the server has no calendar or address book yet, Calendar and Contacts offer to create one where the server allows it.
- The password is kept in the operating system's secret store, like any other. Available in the desktop app only.

## Calendars from a web address

Calendar → **Add calendar** (or Settings → Accounts) subscribes to a published calendar from a `webcal:` or `https:` address. It is read-only, refreshed in the background, and its address is kept in your system's secret store.

## Shared mailboxes

On JMAP accounts, mailboxes, calendars and address books that other people share with you appear as accounts of their own, and you can share yours. Where the owner allows it, you can send on their behalf.

## Not supported yet

- Sign-in with OAuth (Gmail and Microsoft 365 "Sign in with…"). If your provider allows app passwords, use one (see [Gmail and iCloud Mail](#gmail-and-icloud-mail)).
- Exchange protocols (MAPI, EWS, ActiveSync). These are out of scope.
- CalDAV and CardDAV in the web client. They are available in the desktop app.
