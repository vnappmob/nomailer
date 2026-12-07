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

## Verifying a download

NoMailer is published only on this repository's [GitHub Releases](https://github.com/vnappmob/nomailer/releases) and on the project website's download page. A copy from anywhere else, or a renamed fork that presents itself as NoMailer, is not the project's: do not install it, and report it as described above (a link to the page and a description is enough; do not send the file to others).

Each release holds `SHA256SUMS.txt` (one SHA-256 line per file) and a GitHub build provenance attestation for each installer (D99).

- Checksum, macOS and Linux: `shasum -a 256 -c --ignore-missing SHA256SUMS.txt` in the folder that holds the download.
- Checksum, Windows (PowerShell): `Get-FileHash <file> -Algorithm SHA256`, compared with the file's line in `SHA256SUMS.txt`.
- Provenance, any system with the GitHub CLI: `gh attestation verify <file> --repo vnappmob/nomailer`. It succeeds only for a file built by this repository's release workflow.
- macOS: `spctl -a -vv /Applications/NoMailer.app` and `codesign -dv --verbose=2 /Applications/NoMailer.app` show that the app is signed with an Apple Developer ID and notarized, and which identity signed it.
- Windows and Linux builds are unsigned previews, so the checksum and the attestation are the way to check them.

A checksum file downloaded from the same place as a tampered installer proves nothing by itself; the attestation is the stronger check.

## Scope

Vulnerabilities in NoMailer's own code, its release packages and its website. Vulnerabilities in third-party servers or libraries should be reported to their maintainers; tell us as well if NoMailer is affected.

Notes on the security model:

- Passwords and sign-in tokens are kept only in the operating system's secret store (Keychain on macOS, Credential Manager on Windows, Secret Service on Linux), never in the local database, logs or problem reports (architecture invariant 8).
- HTML mail is sanitized in the core and shown in a sandboxed frame; remote images are blocked until the user allows them (invariant 7, D52).
- Updates are signed with the project's update key and refused when the signature does not match. The macOS app is signed with a Developer ID and notarized; Windows packages are not signed yet (D54). Releases also carry checksums and build provenance attestations (D99).
- See "Security" in [docs/02-architecture.md](docs/02-architecture.md).
