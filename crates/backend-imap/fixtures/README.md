# IMAP transcripts

Synthetic IMAP sessions used by the tests in `src/backend.rs`. They were
written by hand from the response grammar in RFC 9051 and RFC 7162, not
recorded from a real mailbox. Addresses use the reserved `example.org` and
`example.com` domains (RFC 2606) and all content is invented.

The format is described in `src/mock.rs`.

## ManageSieve transcripts

The `*.sieve` files are ManageSieve sessions (RFC 5804) for the tests in
`src/managesieve.rs` and `src/sieve_tests.rs`, in the format described in the
`mock` module of `src/managesieve.rs`. `sieve-session.sieve` follows the shape
of an exchange recorded with a test server on 2026-11-30, with the host, the
user, the implementation string, the greeting text and the script content
replaced; the others are written by hand from the grammar in RFC 5804
section 4. The user is `user@example.test` and the password `test-password`.

## Sign-in refusals (card p5-12)

`signin-google.*` and `signin-apple.*` are refused sign-ins on the host names
of Gmail and iCloud Mail, for the sign-in profiles and the server text passed
on to the user. They are written by hand; the server texts are not verified
against either provider, since no test mailbox exists there. The user is
`user@example.test`.

## Rules on this computer (card p5-14)

`rules-on-arrival.imap` is an IMAP server without ManageSieve, with
capabilities like those an iCloud Mail session is expected to show
(`CONDSTORE` without `QRESYNC`, no Gmail extension; unverified against
iCloud Mail). Two syncs: the first is the baseline, the second brings two
new Inbox messages for the local rules to file. Written by hand; the user
is `user@example.test`.

## Token sign-in (card ux-62)

`xoauth2-*.imap` are `AUTHENTICATE XOAUTH2` sessions (D84): accepted,
refused with a base64 JSON challenge, on a server that does not list
`AUTH=XOAUTH2`, and after `STARTTLS`. They are written by hand from
Microsoft's documentation of IMAP, POP and SMTP with OAuth and the shape of
the `XOAUTH2` error status; no Microsoft 365 or Outlook.com test mailbox
exists yet, so Exchange Online's real replies are unverified until a
recorded session replaces them. The user is `user@example.test` and the
token `synthetic-access-token`.
