# 1. Vision and scope

## Background

Many small organizations run their mail on standard IMAP and POP3 servers and use Outlook as the client. Their habits are shaped by Outlook, and their history often lives in local PST files. At the same time, modern servers such as Stalwart offer JMAP, which makes a fast, offline-capable client far simpler to build than it is on IMAP.

nomailer is a client for that transition: modern underneath, familiar on the surface.

## Product goal

A person who uses Outlook today can switch to nomailer in an afternoon, without losing old mail and without relearning everyday actions.

Three commitments to users:

1. **Nothing is lost.** Mail in PST files can be imported to the server with its folder structure intact. Calendars and contacts come across too.
2. **It feels familiar.** Three-pane layout, Outlook-style keyboard shortcuts, drag and drop, separate compose windows, signatures and rules.
3. **It is fast.** The UI reads from local data, so the mailbox appears immediately. Reading and composing keep working on a slow or absent connection.

## Audience

| Group | Situation today | What they need |
|---|---|---|
| Outlook users on IMAP | Mail lives on the server | A familiar interface; the option to run both clients side by side |
| Outlook users on POP3 | Mail lives in local PST files | PST import, after which their mail lives on the server |
| Outlook users who rely on calendar and contacts | Scheduling lives in Outlook | Calendar, contacts and meeting invitations that interoperate with Outlook and Google Calendar |
| Webmail users | Browser only | A web client with the same interface as the desktop app |
| Server operators | Run JMAP-capable servers | A client that makes full use of JMAP |

## Scope

### In scope for 1.0

**Platforms**
- macOS desktop, then Windows (D13).
- Web client (online only).

**Mail**
- JMAP accounts, multiple accounts.
- Read, compose (HTML), reply, forward, attachments, drafts, signatures.
- Folders, flags, drag and drop, search.
- Conversation view and single-message view.
- Server-side rules and vacation responses.
- Send later, delivery and read receipts, the mailbox quota shown to the user (D40).
- Shared mailboxes and delegation: folders another user shares, sending as or on behalf of another address (D40).
- Categories on mail and events, and follow-up flags with due dates (D40).
- PST import.

**Calendar and contacts**
- Contacts: sync, autocomplete while composing, contact groups.
- Calendar: day, week and month views; create and edit events; recurrence; reminders.
- Meeting invitations: receive, respond, send.
- Shared calendars and address books, and calendar delegation (D40).
- Import of calendars and contacts from Outlook.
- Read-only subscriptions to published calendars (`webcal:`), on the desktop (D59).

**Distribution**
- Signed installers, automatic updates, system notifications.

### After 1.0

- IMAP + SMTP adapter for mailboxes on servers without JMAP.
- CalDAV and CardDAV for accounts on those servers.
- Basic POP3.
- iOS and Android.
- OAuth sign-in for Gmail and Microsoft 365.
- OpenPGP or S/MIME.
- Interface translations (the 1.0 interface is in English).
- Linux packages. Until then, releases carry unsupported Linux preview builds (AppImage, deb, rpm) made by the release workflow (D54).

### Out of scope

- Exchange protocols (MAPI, EWS, ActiveSync).
- Outlook add-ins or macros.
- A mail server. nomailer is a client only.
- AI features, for now.

## Design principles

1. **Offline-first.** The UI reads only from the local store. Every write goes through a durable queue and is replayed when the network returns.
2. **A JMAP-shaped data model.** IMAP and POP3 are adapters that map onto that model, not the other way round.
3. **One core, several shells.** Logic lives in the Rust core. Desktop, web and mobile are presentation layers.
4. **Familiarity is a requirement.** For everyday actions, when "nicer" and "what an Outlook user expects" disagree, the expected behaviour wins. Alternatives can be offered as settings.
5. **Dogfood first.** Nothing ships to users that the maintainers have not used daily for at least two weeks.
6. **Standards over invention.** Prefer published standards (JMAP, JSContact, JSCalendar, iCalendar, vCard, Sieve) to private formats.

## Success criteria

| Milestone | Measured by |
|---|---|
| Daily driver | A maintainer uses nomailer as their only client for two consecutive weeks |
| Pilot | Two or three pilot users rely on it daily for a month, with no one returning to their previous client because of a blocking defect |
| Calendar parity | A pilot user who depends on Outlook's calendar switches completely |
| Web client | Pilot users replace their existing webmail with the nomailer web client |

Performance targets, measured on a 50,000-message mailbox:

| Metric | Target |
|---|---|
| Launch to visible message list | under 1 s |
| Switching folders | under 100 ms |
| First local search result | under 300 ms |
| Idle memory use | under 300 MB |

These are targets. They were first measured on 2026-11-22 on a synthetic 50,000-message mailbox and met; the numbers and what is still unverified are in the P1 status of the [roadmap](03-roadmap.md).
