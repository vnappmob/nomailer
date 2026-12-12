# 4. Moving to NoMailer

This document describes how existing users are expected to adopt NoMailer; Outlook users, who often keep history in PST files, are the main case. It drives the requirements for phases P2 and P3 of the [roadmap](03-roadmap.md).

## Server prerequisite

Up to 1.0, NoMailer connects over JMAP. The reference server, Stalwart, serves the same mailbox over JMAP, IMAP and POP3 at once. That has a useful consequence for adoption:

- Existing clients, including Outlook, keep working against the server unchanged.
- NoMailer can be introduced alongside them, on the same mailbox.
- Calendars and contacts are available from the same server.

Organizations whose server does not offer JMAP can use NoMailer once the IMAP adapter ships in phase P5. Migrating a mail server is outside the scope of this project.

## Adoption paths

### Outlook with an IMAP account

1. Install NoMailer and sign in with an email address and password.
2. Use it alongside Outlook on the same mailbox. There is no cut-over date.
3. Import signatures. Recreate rules as server-side rules.
4. Import calendar and contacts if they are stored locally in Outlook.
5. Remove Outlook when it is no longer being opened.

Running side by side is the main advantage of this path. The user does not have to commit in advance.

### Outlook with a POP3 account

With POP3, the user's history is in a local PST file, not on the server.

1. Check the mailbox quota. A PST that has accumulated for years can be very large.
2. Sign in to NoMailer. New mail arrives as usual.
3. Import the PST. Messages are uploaded to the server and the folder structure is preserved.
4. Verify per-folder message counts between the PST and the server.
5. From this point the user's mail lives on the server and is available from any client.

### Calendar and contacts

| Source | Path |
|---|---|
| Calendar and contacts stored in a PST | Imported with the PST import |
| Exported `.ics` or `.vcf` files | File import |
| Contacts exported as CSV | CSV import with column mapping |
| An existing CalDAV or CardDAV server | Added from Settings, Add account, Calendars and contacts, by address or server URL; read-write, paired with a mail account if you like (D83, desktop only) |

#### How the import behaves

- **From a PST file.** The folder preview lists calendar and contact folders beside the mail folders, with counts of events and contacts; they are chosen by default. Events go into one new calendar and contacts into one new address book, named by the user (default `Imported from <file name>`). Tasks, notes and journal entries are shown as not imported and are counted when skipped. The report lists, per folder, the items imported, skipped and failed, and what was left out (attachments, changed occurrences of a recurring event, Exchange-type email addresses).
- **From a file.** Settings, Import data files, "Import a file…": an `.ics` file into a calendar, a `.vcf` or CSV file into an address book, each into an existing one or a new one. A preview shows how many items were found and the first five.
- **CSV.** Outlook's export (File, Open & Export, Import/Export, Export to a file, Comma Separated Values) is matched by its English column titles; every column can be assigned to a contact field by hand, and the preview follows. If accents look wrong, the text encoding can be changed.
- **Safe to repeat.** Items keep their identity from the source, so importing the same file again, or resuming an interrupted import, adds nothing twice. A CSV row has no identity of its own; it gets one from its content, so an edited row is a new contact.
- **Offline.** Items are saved on the computer first and sent to the server in the background.
- **Meetings.** Importing never sends invitations or updates to attendees.
- **Times.** Single events keep their moment in time; recurring events keep their local clock time and are shown in the viewer's zone as written, which is right when the viewer is in the zone the event was made in.

Meeting invitations are exchanged over email using iTIP, so users on NoMailer can schedule with users on Outlook, Google Calendar and Apple Calendar.

### Webmail users

1. Open the NoMailer web client and sign in.
2. Run both webmail clients in parallel for a few weeks.
3. Export the address book from the old webmail and import it.
4. Retire the old webmail and redirect its address.

## PST import requirements

| Requirement | Detail |
|---|---|
| Preview before import | Show the folder tree with message counts; let the user choose folders |
| Fidelity | Preserve folder hierarchy, read state, flags, dates, attachments and headers |
| Scale | Handle files of tens of gigabytes without loading them into memory |
| Resumable | An interrupted import continues without creating duplicates |
| Verifiable | Produce a report of per-folder counts for source and destination |
| Legacy formats | Read both ANSI and Unicode PST files |
| Non-mail items | Import calendar items and contacts; skip tasks and notes, and report what was skipped |

## What users will notice

| In Outlook | In NoMailer |
|---|---|
| Three-pane layout, reading pane right or bottom | Same by default |
| Keyboard shortcuts | The familiar set by default |
| Rules run in the client | Rules run on the server, so they apply to every device |
| Local PST archive | Mail stays on the server; the local copy is a cache |
| Send/Receive button | Sync is continuous; `F9` forces a sync |
| Add-ins and macros | Not supported |
| Exchange-only features | Not supported |

## Known side effects of changing servers

These apply to any server migration and are listed so that operators can warn users in advance:

- Outlook with an IMAP account may download every folder again after the server changes.
- Outlook with a POP3 account set to leave mail on the server may download all messages again, because message identifiers change.
- Client-side rules in Outlook keep working only while Outlook is running; recreating them on the server is recommended.

In NoMailer, an account follows a change of server without being removed (card ux-41, on desktop; see [Changing an account's settings](02-architecture.md#changing-an-accounts-settings-card-ux-41-d51)):

- A new host name, port or security setting for the same mailbox only reconnects; nothing is downloaded again.
- A mailbox moved to another server, or reached through another protocol (for example IMAP to JMAP), is downloaded again after a confirmation. The account keeps its name, colour, signatures, drafts and Outbox; pending read and flag changes are made again on the new server, and moves or deletions that cannot be matched safely are listed as not made.
- Mail of a POP3 account, which exists only on the computer, is never deleted: after a switch to a server that keeps mail, it stays in local folders "On this computer" and can be uploaded to the server at the switch or later ("Upload to server…", or by dragging messages onto a server folder). Local copies that the server also holds can be removed after a confirmation.
- A POP3 account moved to another POP3 server keeps its mail in "On this computer" and downloads either only new mail or everything on the new server, without storing a message twice.
