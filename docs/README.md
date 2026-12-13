# NoMailer documentation

An open-source, offline-first client for mail, calendar and contacts, built on JMAP with IMAP and POP3: a self-hostable, open-standards alternative to Exchange-based mail and calendaring.

**Status:** the mail MVP (D22) is built on macOS: the desktop app reads, sends, files, searches and queues mail from a JMAP account, with early versions of several P2 items. The [roadmap](03-roadmap.md) lists the status of each item. To build and run the app, see the [README](../README.md#build-and-run). Dates in these documents are targets that assume one full-time maintainer and will be revised as work progresses.

## Documents

| # | Document | What it covers |
|---|---|---|
| 1 | [Vision and scope](01-vision-and-scope.md) | What NoMailer is, who it is for, what is in and out of scope, how success is measured |
| 2 | [Architecture](02-architecture.md) | Technology choices, system components, data model, design constraints |
| 3 | [Roadmap](03-roadmap.md) | Phases, target dates, deliverables and exit criteria |
| 4 | [Moving to NoMailer](04-moving-from-outlook.md) | How existing users, Outlook and webmail users among them, are expected to adopt NoMailer |
| 5 | [Risks and decisions](05-risks-and-decisions.md) | Risk register, decision log, open questions |
| 6 | [Design system](06-design-system.md) | Design tokens, components, density and theming of the user interface |
| 7 | [Deploying the web client](07-deploying-the-web-client.md) | Hosting the web client beside a JMAP server |
| 8 | [Performance](08-performance.md) | What is measured, how, the current results and the results of past releases |

## At a glance

- **Product:** a desktop client (macOS first, then Windows) for mail, calendar and contacts, plus a web client that shares the same UI and core.
- **Stack:** a shared Rust core, a Tauri 2 desktop shell, a Svelte UI, and SQLite with FTS5 for local storage. The core also compiles to WebAssembly for the web client.
- **Protocol order:** JMAP first, then IMAP + SMTP, then POP3.
- **Reference server:** [Stalwart](https://stalw.art). Any standards-compliant JMAP server is a supported target.
- **Target for 1.0:** 2027-02-28 (D45).

## Conventions

- Documentation in this repository is written in English.
- A decision is recorded once in the [decision log](05-risks-and-decisions.md#decision-log). To change one, add a new entry that supersedes it rather than editing the original.
- Statements that have not been verified are marked as such and are tracked in [Architecture: open technical questions](02-architecture.md#open-technical-questions).

## Trademarks

Microsoft, Outlook, Exchange, Microsoft 365 and Windows are trademarks of the Microsoft group of companies. Apple, Mac and macOS are trademarks of Apple Inc., registered in the U.S. and other countries and regions. Gmail is a trademark of Google LLC. Other names are trademarks of their respective owners. NoMailer is an independent project and is not affiliated with, sponsored or endorsed by any of them.
