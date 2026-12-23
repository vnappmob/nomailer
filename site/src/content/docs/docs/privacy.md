---
title: Privacy
description: What NoMailer stores, where, and what it sends.
sidebar:
  order: 5
---

NoMailer has no accounts of its own, no ads and no analytics. It talks to the mail servers you add and, to look for a new version, to GitHub. It sends a problem report only when you press Send in Report a problem, and to nothing else unless you ask it to.

## What goes over the network

| When | Where to |
| --- | --- |
| Adding an account | Your mail domain and its mail hosts, to find the server ([how](/docs/accounts/#finding-the-server)) |
| Syncing, sending, changing mail | Your mail servers |
| At start-up, every hour and when you come back to the window, and when you choose **Check for updates** | GitHub, to read the latest release's information. Nothing about you or your mail is sent, and an update is installed only when you choose to. |
| You allow pictures in a message | The hosts those pictures come from (below) |
| You press Send in **Report a problem** | The support contact you or your administrator set, as a message from your own account ([Problem reports](#problem-reports)) |
| You open a link in a message | Your browser, to the site the link names; NoMailer asks first when the link looks suspicious |

## Remote images

Senders can put pictures in a message that load from their own servers. Loading one tells the sender that you opened the message, when, and roughly from where. So NoMailer holds them back by default:

- A notice above the message says how many were blocked and offers **Show images** (remembered for that message), **Always from** the sender's address, or **Always from** their domain. Public mail providers can't be trusted as a whole domain.
- Messages in Junk never load remote pictures.
- A reply or forward in Sent and Drafts loads them only where the message you answered or forwarded does. Your other messages there ask first, too, unless you chose **Always show**.
- Pictures are fetched over HTTPS only and without telling the sender which page you were on.
- Images that only report that you opened a message (trackers) stay blocked even after **Show images**, and the notice says how many were blocked.
- Fonts, frames, scripts and other remote content in a message are always removed.

Settings → Privacy lets you choose **Ask** (the default), **Always show** or **Never load**, and review the senders and domains you trusted.

## Unsubscribe

Mail from a mailing list shows **Unsubscribe**. NoMailer uses the list's one-click request where it offers one, otherwise a message to the list or its web page. It is never offered for mail in Junk.

## Stored on your computer

- Mail, calendars and contacts are kept in a local database in the app's data folder, so the app opens fast and works offline. How far back message contents are kept, and how much space they may take, is set per account. Removing an account removes its data.
- Passwords are stored only in your operating system's secret store (the Keychain on macOS), never in the database, settings or logs.
- A small log file helps with troubleshooting. It never contains message content, addresses or passwords. Errors in the app's own windows are written to it too, redacted and limited in number; they stay on your computer unless you send a problem report.

## Problem reports

**Report a problem…** (in the More menu, the tray menu, or beside an error) builds a plain-text report (versions, counts, recent errors and log lines) with accounts numbered, not named, and shows you the whole text beside a box for your description. Nothing is sent until you press **Send**. Then it goes to the support contact as an ordinary message from your own account: it waits in the Outbox while you are offline, and a copy is kept in Sent Items. The support contact is an address set in Settings → Diagnostics, usually by whoever sets up NoMailer for you; there is no default, and the report never goes to the project's developers unless you set that address yourself.

Without a support contact, the dialog saves the report to a file, as Settings → Diagnostics does, and you decide whether to attach it to an issue. The report never includes message content, subjects, other people's addresses, server names or passwords, and NoMailer collects no telemetry.

## The website

This website sets no cookies and has no analytics. The download button asks GitHub's public API for the latest release.
