# Rendering corpus (card ux-104, D100)

Input of `tests/render_corpus.rs`. Every `.eml` is rendered through the core
and checked against the invariants in `tests/render_corpus_support/checks.rs`.
All addresses use `example.test`; remote hosts are `images.example.test`,
`fonts.example.test` and `www.example.test`. Nothing here comes from real mail.

## `syn-*.eml`: hand-written

Written for this repository, one per hard pattern (full documents with
`<head>` and `<title>`, Outlook conditional comments and VML, `<!--[if !mso]>`
blocks, media queries including `prefers-color-scheme`, hidden preheaders,
nested tables ten deep, `bgcolor` and `background` attributes, `<center>` and
`<font>`, `cid:` pictures, base64 and broken quoted-printable bodies, legacy
charsets, `multipart/related` inside `multipart/alternative`, text-only mail,
very long lines, bidirectional text, `<base href>`, `<noscript>`,
`<template>`, `<svg>`, forms, hostile markup, entities, tracking pixels,
mobile-only images, background addresses with query strings).
Licence: Apache-2.0, like the repository.

## `ext-*.eml`: converted from open-source templates

HTML templates published under the MIT licence, wrapped as a single-part
`text/html` message in quoted-printable. Their licence text (MIT: permission
to use, copy, modify and distribute, provided the copyright notice and
permission notice are included) is reproduced in `LICENCES.md`. Changes
made: remote image hosts replaced by `https://images.example.test`, other
web hosts by `https://www.example.test`, every e-mail address by
`sender@example.test`; nothing else was edited.

| Files | Source | Commit or version | Licence and notice |
|---|---|---|---|
| `ext-cerberus-fluid`, `-hybrid`, `-responsive` | https://github.com/TedGoas/Cerberus (`cerberus-*.html`) | `af3cec9dd12fbbea0c6e9a1b0bf82a0479726957` | MIT, Copyright (c) 2017 Ted Goas |
| `ext-leemunroe-email`, `-email-inlined` | https://github.com/leemunroe/responsive-html-email-template (`email.html`, `email-inlined.html`) | `60b5b6ddf9600e4b7d7e1ef60e5a3a8f1e56e186` | MIT, Copyright (c) [2013] Lee Munroe |
| `ext-foundation-basic`, `-hero`, `-newsletter`, `-order`, `-sidebar-hero` | https://github.com/foundation/foundation-emails (`templates/*.html`, Inky source, compiled with `inky` 1.5.0 into tables, wrapped with `dist/foundation-emails.css` and the CSS inlined with `juice` 10.0.0, both MIT) | `7a37ae4cad4f97068f8257ba92a67a261080e3c5` | MIT, Copyright (c) 2017 Foundation, inc. |
| `ext-mjml-promo`, `ext-mjml-gallery` | MJML 4.15.3 (MIT, Copyright (c) 2016 Mailjet SAS, https://mjml.io) compiling two small `.mjml` sources written for this repository | npm `mjml@4.15.3`, from the project's `mjmlio/mjml` repository at `b1483fabafd3414f4d2f2bae7e4cca14a251396e` | The MJML output is the work of MJML's generator; the sources are Apache-2.0 |

Not included, on purpose: `mjmlio/email-templates` and
`mailchimp/email-blueprints` (no licence file in the repository, so no
right to copy them) and `ColorlibHQ/email-templates` (a licence file without
a copyright holder, and templates with third-party content, so the terms are
unclear).

## Adding a message

Add a file, run `cargo test -p nomailer-core --test render_corpus`. A new
invariant failure is either a sanitizer bug (add the file and invariant to
`KNOWN_FAILURES` with the reason, and report it) or a limit of the visible-text
reader in `tests/render_corpus_support/visible.rs` (fix the reader).
