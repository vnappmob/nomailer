---
title: Migrating to NoMailer
description: Bring your mail, calendar and contacts across, and what works the same.
sidebar:
  order: 3
---

This page is for people who want to switch to NoMailer from another client without losing old mail or relearning everyday actions. It is written for Outlook users first, because most of them have old mail in PST data files. NoMailer is a client only: it needs a mail server, and works best with one that offers JMAP (for example [Stalwart](https://stalw.art), which serves the same mailbox over JMAP, IMAP and POP3 at once).

## From Outlook

### If your Outlook uses IMAP

Your mail is already on the server.

1. Add the same account to NoMailer ([Adding accounts](/docs/accounts/)).
2. Use both side by side on the same mailbox. There's no cut-over date.
3. Recreate your signatures and templates, and your rules in Settings → Rules. Settings → Moving from Outlook gathers these steps. Where the server keeps rules they run on every device; otherwise NoMailer runs them on this computer ([Rules](/docs/accounts/#rules)).
4. Import calendars and contacts if Outlook keeps them on your computer (below).
5. Stop opening Outlook when you no longer need it.

### If your Outlook uses POP3

Your history is in a PST file on your computer, not on the server.

1. Check your mailbox quota: a PST that has grown for years can be large.
2. Add your account to NoMailer. New mail arrives as before.
3. Import the PST (below). Messages are uploaded to the server with their folders.
4. Compare the per-folder counts in the import report.

From then on your mail lives on the server and any client can reach it.

If you keep using POP, NoMailer keeps your folders on this computer and runs your rules as mail is downloaded, much as Outlook did. When you later move the account to IMAP or JMAP on the same server, the mail kept only on this computer can be uploaded there ([Moving to another server](/docs/accounts/#moving-to-another-server)).

## Between your own accounts

Right-click a folder, or drag it onto another of your accounts, to copy it there, optionally with its subfolders. Messages already in the target are skipped, and a copy that is stopped can be resumed.

## Importing a PST file (Outlook data file)

Settings → Import → **Import a .pst file…**

- A preview shows the folder tree with message counts; choose the folders to bring across.
- Folders, read state, flags, dates, attachments and headers are kept.
- Large files are read in pieces, never loaded whole.
- An interrupted import continues where it stopped, without duplicates.
- Calendar and contact folders are imported into a new calendar and a new address book. Tasks, notes and journal entries are skipped and counted in the report.
- The report lists, per folder, what was imported, skipped or failed.

## Calendars and contacts from files

Settings → Import → **Import a file…**

| File | Goes into |
| --- | --- |
| `.ics` | A calendar, existing or new |
| `.vcf` | An address book, existing or new |
| CSV (Outlook's contact export) | An address book; columns are matched by their English titles and can be reassigned by hand |

Importing the same file again adds nothing twice. Importing never sends invitations or updates to meeting attendees.

## What works the same in NoMailer, and what doesn't

| In Outlook | In NoMailer |
| --- | --- |
| Three panes, reading pane right or bottom | The same |
| Keyboard shortcuts | The familiar set ([list](/docs/shortcuts/)) |
| Rules run in Outlook | Rules run on the server where it keeps them (JMAP, IMAP with ManageSieve), otherwise on this computer |
| Local PST archive | Mail stays on the server; the local copy is a cache |
| Send/Receive | Sync is continuous; <kbd>F9</kbd> syncs now |
| Meeting invitations | Sent and answered as standard iCalendar email, with a scheduling assistant |
| Quick Parts, templates | Templates and quick text, kept on the server |
| Follow-up flags, categories, importance | The same |
| Add-ins, macros, Exchange-only features | Not supported |
