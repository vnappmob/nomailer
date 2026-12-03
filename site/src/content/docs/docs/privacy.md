---
title: Privacy
description: What NoMailer stores, where, and what it sends.
sidebar:
  order: 5
---

NoMailer has no accounts of its own, no ads and no analytics. It talks to the mail servers you add and, to look for a new version, to GitHub; to nothing else unless you ask it to.

## What goes over the network

| When | Where to |
| --- | --- |
| Adding an account | Your mail domain and its mail hosts, to find the server ([how](/docs/accounts/#finding-the-server)) |
| Syncing, sending, changing mail | Your mail servers |
| At start-up, every hour and when you come back to the window, and when you choose **Check for updates** | GitHub, to read the latest release's information. Nothing about you or your mail is sent, and an update is installed only when you choose to. |
| You allow pictures in a message | The hosts those pictures come from (below) |

## Remote images

Senders can put pictures in a message that load from their own servers. Loading one tells the sender that you opened the message, when, and roughly from where. So NoMailer holds them back by default:

- A notice above the message says how many were blocked and offers **Show images** (remembered for that message), **Always from** the sender's address, or **Always from** their domain. Public mail providers can't be trusted as a whole domain.
- Messages in Junk never load remote pictures.
- Your own messages in Sent and Drafts load them.
- Pictures are fetched over HTTPS only and without telling the sender which page you were on.
- Images that only report that you opened a message (trackers) stay blocked even after **Show images**, and the notice says how many were blocked.
- Fonts, frames, scripts and other remote content in a message are always removed.

Settings → Privacy lets you choose **Ask** (the default), **Always show** or **Never load**, and review the senders and domains you trusted.

## Unsubscribe

Mail from a mailing list shows **Unsubscribe**. NoMailer uses the list's one-click request where it offers one, otherwise a message to the list or its web page. It is never offered for mail in Junk.

## Stored on your computer

- Mail, calendars and contacts are kept in a local database in the app's data folder, so the app opens fast and works offline. How far back message contents are kept, and how much space they may take, is set per account. Removing an account removes its data.
- Passwords are stored only in your operating system's secret store (the Keychain on macOS), never in the database, settings or logs.
- A small log file helps with troubleshooting. It never contains message content, addresses or passwords.

## Problem reports

Settings → Diagnostics → **Save problem report…** builds a plain-text report (versions, counts, recent errors and log lines) with accounts numbered, not named. You see the whole text before it is saved, and nothing is sent: you decide whether to attach it to an issue.

## The website

This website sets no cookies and has no analytics. The download button asks GitHub's public API for the latest release.
