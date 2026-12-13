# 1. Vision and scope

## Background

Mail, calendars and contacts are among the last everyday tools that many organizations still run on a closed, vendor-specific stack: an Exchange-based server and the client that goes with it. The open alternatives have long been held back by their protocols. IMAP, POP3, CalDAV and CardDAV were designed for always-connected clients and leave offline use, push and efficient sync to each implementation.

JMAP (RFC 8620 for the protocol, RFC 8621 for mail) changes that for mail, and its calendar and contacts specifications aim to do the same for the rest (their status as standards is unverified here). Servers such as Stalwart serve them today and are simple to host. A survey of open-source clients on 2026-11-28 found no complete desktop client built on JMAP for mail, calendars and contacts together (D60). That gap is the opportunity.

NoMailer is that client: an open-source, offline-first client for mail, calendar and contacts, built on JMAP with IMAP and POP3 for servers that lack it. It is a self-hostable, open-standards alternative to Exchange-based mail and calendaring: an organization runs its own server, keeps its data, and gives its people a desktop and web client that is fast and easy to pick up. NoMailer is a client only; it does not include a server.

## Product goal

An organization that wants to run its own mail, calendar and contacts on open standards can move to NoMailer and a JMAP server, and its people can work in an afternoon without losing old mail and without relearning everyday actions.

Four commitments:

1. **Open standards.** JMAP first. Calendars and contacts are exchanged as JSCalendar, JSContact, iCalendar and vCard, rules as Sieve. No private formats, no lock-in.
2. **Your server, your data.** Mail, calendars and contacts live on a server the user or their organization chooses, and the local copy is a cache. Passwords stay in the operating system's secret store; NoMailer collects no telemetry.
3. **Nothing is lost when you move.** Mail in PST data files (the file format Outlook writes) can be imported to the server with its folder structure intact. Calendars and contacts come across too, from PST files and from `.ics`, `.vcf` and CSV files.
4. **It is fast, and familiar to business users.** The UI reads from local data, so the mailbox appears immediately, and reading and composing keep working on a slow or absent connection. The layout is a plain three-pane one with drag and drop, separate compose windows, signatures, rules and the keyboard shortcuts business users already know.

## Audience

| Group | Situation today | What they need |
|---|---|---|
| Organizations that want to run their own server | Hosted, Exchange-based mail and calendaring, or an older IMAP setup | A self-hostable stack on open standards, and a client that makes full use of it |
| Server operators | Run JMAP-capable servers | A client that makes full use of JMAP: push, server-side rules, shared mailboxes, calendars |
| Business users on IMAP | Mail lives on the server | A familiar interface; the option to run both clients side by side |
| Business users on POP3 | Mail lives in local PST data files | PST import, after which their mail lives on the server |
| Users who rely on calendar and contacts | Scheduling lives in their current client | Calendar, contacts and meeting invitations that interoperate with the calendars other people use |
| Webmail users | Browser only | A web client with the same interface as the desktop app |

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
- PST import (Outlook data files).

**Calendar and contacts**
- Contacts: sync, autocomplete while composing, contact groups.
- Calendar: day, week and month views; create and edit events; recurrence; reminders.
- Meeting invitations: receive, respond, send.
- Shared calendars and address books, and calendar delegation (D40).
- Import of calendars and contacts from PST data files, `.ics`, `.vcf` and CSV files.
- Read-only subscriptions to published calendars (`webcal:`), on the desktop (D59).

**Distribution**
- Signed installers, automatic updates, system notifications.

### After 1.0

- IMAP + SMTP and POP3 adapters for mailboxes on servers without JMAP are built early (D33, D34) and used by the desktop app; their phases (P5, P6) close after 1.0 on their own exit criteria.
- CalDAV and CardDAV for accounts on servers without JMAP calendars and contacts (D59); started early in the desktop app (D83).
- iOS and Android.
- OAuth sign-in for Gmail. OAuth sign-in for Microsoft 365 and Outlook.com mailboxes over IMAP and SMTP is built early in the desktop app (D84); Exchange and Microsoft Graph calendars and contacts stay out of scope.
- OpenPGP or S/MIME.
- Interface translations (the 1.0 interface is in English).
- Linux packages. Until then, releases carry unsupported Linux preview builds (AppImage, deb, rpm) made by the release workflow (D54).

### Out of scope

- Exchange protocols (MAPI, EWS, ActiveSync).
- Add-ins or macros of other mail clients.
- A mail server. NoMailer is a client only.
- AI features, for now.

## Design principles

1. **Offline-first.** The UI reads only from the local store. Every write goes through a durable queue and is replayed when the network returns.
2. **A JMAP-shaped data model.** IMAP and POP3 are adapters that map onto that model, not the other way round.
3. **One core, several shells.** Logic lives in the Rust core. Desktop, web and mobile are presentation layers.
4. **Familiar workflows for business users.** For everyday actions, when "nicer" and "what business users already expect" disagree, the expected behaviour wins. Conventions that many users share, such as the keyboard shortcuts of widely used mail clients, are followed where the platform allows; no single product is the yardstick (D60). Alternatives can be offered as settings.
5. **Dogfood first.** Nothing ships to users that the maintainers have not used daily for at least two weeks.
6. **Standards over invention.** Prefer published standards (JMAP, JSContact, JSCalendar, iCalendar, vCard, Sieve) to private formats.

## Success criteria

| Milestone | Measured by |
|---|---|
| Daily driver | A maintainer uses NoMailer as their only client for two consecutive weeks |
| Pilot | Two or three pilot users rely on it daily for a month, with no one returning to their previous client because of a blocking defect |
| Calendar parity | A pilot user who depends on their current calendar client switches completely |
| Web client | Pilot users replace their existing webmail with the NoMailer web client |

Performance targets, measured on a 50,000-message mailbox:

| Metric | Target |
|---|---|
| Launch to visible message list | under 1 s |
| Switching folders | under 100 ms |
| First local search result | under 300 ms |
| Idle memory use | under 300 MB |

These are targets. They were first measured on 2026-11-22 on a synthetic 50,000-message mailbox and met; the numbers and what is still unverified are in the P1 status of the [roadmap](03-roadmap.md), and the later results in [Performance](08-performance.md).
