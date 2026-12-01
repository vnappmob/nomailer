# Security policy

## Supported versions

Security fixes go into the latest release only. Installed apps receive them through the built-in updater (Settings, About, Check for updates).

| Version | Supported |
|---|---|
| 0.1.x (latest) | Yes |
| Older | No |

## Reporting a vulnerability

Please do not report security vulnerabilities in public issues, pull requests or discussions.

Report them privately through GitHub private vulnerability reporting (decision D15): open the repository's **Security** tab and choose **Report a vulnerability**. This is the only reporting channel; the project does not list an email address.

## What to include

- A description of the issue and its impact.
- The affected component and version or commit.
- Steps to reproduce, or a proof of concept.
- Whether the issue is already public or known to others.
- Synthetic data only. Do not send real mail, calendar entries, contacts or credentials.

## What to expect

The project is maintained by a small team. The following are targets, not guarantees:

- Acknowledge a report within 7 days.
- Give an assessment and a plan within 30 days.
- Agree a disclosure date with the reporter, and credit them if they wish.

## Scope

Vulnerabilities in NoMailer's own code, its release packages and its website. Vulnerabilities in third-party servers or libraries should be reported to their maintainers; tell us as well if NoMailer is affected.

Notes on the security model:

- Passwords and sign-in tokens are kept only in the operating system's secret store (Keychain on macOS, Credential Manager on Windows, Secret Service on Linux), never in the local database, logs or problem reports (architecture invariant 8).
- HTML mail is sanitized in the core and shown in a sandboxed frame; remote images are blocked until the user allows them (invariant 7, D52).
- Updates are signed with the project's update key and refused when the signature does not match. The macOS app is signed with a Developer ID and notarized; Windows packages are not signed yet (D54).
- See "Security" in [docs/02-architecture.md](docs/02-architecture.md).
