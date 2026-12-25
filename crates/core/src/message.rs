//! Turns a raw message into what the reading pane shows.
//!
//! HTML is sanitized here, in the core, before it reaches the UI
//! (architecture invariant 7). The UI renders the result in a sandboxed
//! frame; the document produced here also carries its own Content Security
//! Policy, so remote content stays blocked even if a sanitizer rule is
//! missed.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use mail_parser::{AddressList, MessageParser, PartKind};

use crate::attachment::AttachmentInfo;
use crate::backend::mail::EmailAddress;

/// Content Security Policy of the document handed to the reading pane:
/// nothing may be fetched, scripts never run, inline styles and `data:`
/// images are allowed.
pub const MESSAGE_CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; form-action 'none'";

/// The policy of a document whose remote images the reader has allowed
/// (privacy settings, or the "Show images" button): the same, except that
/// images may be fetched over HTTPS. Styles, fonts and everything else stay
/// blocked.
pub const MESSAGE_CSP_IMAGES: &str = "default-src 'none'; img-src data: https:; style-src 'unsafe-inline'; font-src data:; form-action 'none'";

/// CSS that can load a resource. The frame's own style must contain none.
#[cfg(test)]
const REMOTE_CSS: &[&str] = &[
    "url(",
    "@import",
    "image(",
    "image-set(",
    "src(",
    "cross-fade(",
    "element(",
    "paint(",
];

/// Largest picture embedded in a message body, decoded: the most a `cid:`
/// picture of received mail may have to be shown, and the most a picture
/// placed in the composer's body may have (card p4-18).
pub const MAX_BODY_PICTURE_BYTES: usize = 5 * 1024 * 1024;

/// Largest total of the pictures shown in, or placed in, one body.
pub const MAX_BODY_PICTURES_TOTAL: usize = 20 * 1024 * 1024;

/// A message ready for the reading pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedMessage {
    pub subject: Option<String>,
    pub from: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    /// The `Date` header, in seconds since the Unix epoch.
    pub date: Option<i64>,
    /// Plain-text body. Converted from HTML when the message has only HTML.
    pub text: Option<String>,
    /// [`Self::text`] in parts, its addresses as links (card ux-140), when
    /// they were asked for, the text is what the reading pane shows (there
    /// is no HTML) and it has an address.
    pub text_segments: Option<Vec<crate::autolink::TextSegment>>,
    /// A complete, sanitized HTML document for a sandboxed frame, or `None`
    /// when the message has no HTML part.
    pub html: Option<String>,
    /// Number of remote images and style references that were removed,
    /// trackers not included.
    pub blocked_remote: usize,
    /// Trackers removed in every mode (card ux-60, D64).
    pub trackers: crate::trackers::TrackerReport,
    /// The attachments, for the list under the header.
    pub attachments: Vec<AttachmentInfo>,
    /// How to leave the mailing list the message came from (card ux-59),
    /// read from its header only. A shell drops it for mail in Junk
    /// ([`crate::unsubscribe::may_offer`]).
    pub unsubscribe: Option<crate::unsubscribe::Unsubscribe>,
    /// The importance the sender marked the message with (card ux-21, D67).
    pub importance: crate::importance::Importance,
    /// The sensitivity the sender marked the message with (card ux-97,
    /// D96); a label only, nothing is enforced.
    pub sensitivity: crate::sensitivity::Sensitivity,
    /// The web links of the body shown, each once (card ux-101, D97); the
    /// `href` of a suspicious one is a stand-in address in [`Self::html`]
    /// and [`Self::text_segments`].
    pub links: Vec<crate::links::MessageLink>,
}

/// Parses and sanitizes a raw RFC 5322 message. A message that cannot be
/// parsed at all yields an empty result rather than an error, so the reading
/// pane can still show the stored summary.
#[must_use]
pub fn render(raw: &[u8]) -> RenderedMessage {
    render_with(raw, false)
}

/// The identity of a raw message as a mailbox keeps it: its `Message-ID`
/// without angle brackets and its `Date` as seconds since the Unix epoch,
/// when it has them (card p4-20: importing a message file).
#[must_use]
pub fn identity(raw: &[u8]) -> (Option<String>, Option<i64>) {
    MessageParser::default()
        .parse(raw)
        .map_or((None, None), |m| {
            (
                m.message_id()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
                m.date().map(|d| d.to_timestamp()),
            )
        })
}

/// The `Message-ID`s of the message this one answers or forwards, without
/// angle brackets (card ux-134, D116): every id of `In-Reply-To`, else, in a
/// forward, the last one of `References`, as NoMailer writes it. `None` when
/// that is in doubt: no such header, an id that readers may take for
/// another, or `References` alone in a message whose subject does not start
/// with `Fwd:` or `Fw:`. A reply has `References` alone when its original
/// had no id, and they are then the original's own (RFC 5322, 3.6.4).
#[must_use]
pub fn answered(raw: &[u8]) -> Option<Vec<String>> {
    let message = MessageParser::default().parse(raw)?;
    let mut ids: Vec<String> = message
        .in_reply_to()
        .map(|list| list.iter().map(str::to_owned).collect())
        .unwrap_or_default();
    if ids.is_empty() && !message.headers().contains("In-Reply-To") {
        let subject = message.subject().unwrap_or_default().trim_start();
        let forward = ["fwd:", "fw:"].iter().any(|p| {
            subject
                .get(..p.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(p))
        });
        if forward {
            ids.extend(
                message
                    .references()
                    .and_then(|list| list.iter().last().map(str::to_owned)),
            );
        }
    }
    (!ids.is_empty() && ids.iter().all(|id| crate::mime::is_plain_id(id))).then_some(ids)
}

/// Like [`render`]; with `allow_images` the HTTPS images of the message are
/// kept and the document's policy lets the frame fetch them. Remote content
/// is blocked by default: every caller that does not hold an explicit
/// decision of the user passes `false`.
#[must_use]
pub fn render_with(raw: &[u8], allow_images: bool) -> RenderedMessage {
    render_in(raw, allow_images, crate::links::Placement::default())
}

/// Like [`render_with`], for a message at `place`: in Junk every web link
/// asks before it opens, and in Sent or Drafts a differing link text does
/// not (card ux-101, D97).
#[must_use]
pub fn render_in(
    raw: &[u8],
    allow_images: bool,
    place: crate::links::Placement,
) -> RenderedMessage {
    render_as(
        raw,
        RenderOptions {
            allow_images,
            place,
            text_links: false,
        },
    )
}

/// How [`render_as`] shows a message.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOptions {
    /// As for [`render_with`].
    pub allow_images: bool,
    /// As for [`render_in`].
    pub place: crate::links::Placement,
    /// Web and email addresses written as plain text become links (card
    /// ux-140, D118). For display only: never set it for a copy that is
    /// sent, quoted or exported.
    pub text_links: bool,
}

/// Renders a message with every option.
#[must_use]
pub fn render_as(raw: &[u8], options: RenderOptions) -> RenderedMessage {
    let RenderOptions {
        allow_images,
        place,
        text_links,
    } = options;
    let Some(message) = MessageParser::default().parse(raw) else {
        return RenderedMessage {
            subject: None,
            from: Vec::new(),
            to: Vec::new(),
            cc: Vec::new(),
            date: None,
            text: None,
            text_segments: None,
            html: None,
            blocked_remote: 0,
            trackers: crate::trackers::TrackerReport::default(),
            attachments: Vec::new(),
            unsubscribe: None,
            importance: crate::importance::Importance::Normal,
            sensitivity: crate::sensitivity::Sensitivity::Normal,
            links: Vec::new(),
        };
    };
    let has_html = message
        .html_body()
        .next()
        .is_some_and(|part| matches!(part.kind(), PartKind::Html));
    let mut shown = Vec::new();
    let mut trackers = crate::trackers::TrackerReport::default();
    let mut links = Vec::new();
    let (html, blocked_remote) = if has_html {
        match crate::charset::html_body(&message) {
            Some(html) => {
                let parts = if contains_ignore_case(&html, "cid:") {
                    inline_parts(&message)
                } else {
                    Vec::new()
                };
                let clean = sanitize_message(&html, allow_images, parts, Some(place), text_links);
                shown = clean.shown_parts;
                trackers = clean.trackers;
                links = clean.links;
                (
                    Some(html_document_with(&clean.html, allow_images)),
                    clean.blocked,
                )
            }
            None => (None, 0),
        }
    } else {
        (None, 0)
    };
    let text = crate::charset::text_body(&message).map(|t| t.into_owned());
    let mut text_segments = None;
    if text_links && html.is_none() {
        let found = text
            .as_deref()
            .and_then(|t| crate::autolink::segments(t, place));
        if let Some((segments, listed)) = found {
            text_segments = Some(segments);
            links = listed;
        }
    }
    let mut attachments = crate::attachment::list(raw);
    for attachment in &mut attachments {
        attachment.shown_in_body = shown.contains(&attachment.index);
    }
    RenderedMessage {
        subject: message.subject().map(str::to_owned),
        from: addresses(message.from()),
        to: addresses(message.to()),
        cc: addresses(message.cc()),
        date: message.date().map(|d| d.to_timestamp()),
        text,
        text_segments,
        html,
        blocked_remote,
        trackers,
        attachments,
        unsubscribe: crate::unsubscribe::of(raw),
        importance: crate::importance::Importance::of(raw),
        sensitivity: crate::sensitivity::Sensitivity::of(raw),
        links,
    }
}

/// A part of the message that a `cid:` reference in its body may show: a
/// picture of an accepted type and size, its type read from its bytes.
struct InlinePart {
    content_id: String,
    /// Position among the message's attachments ([`crate::attachment`]).
    index: usize,
    data_url: String,
    size: usize,
}

/// The parts with a `Content-ID` that may be shown as pictures.
fn inline_parts(message: &mail_parser::Message<'_>) -> Vec<InlinePart> {
    message
        .attachments()
        .enumerate()
        .filter_map(|(index, part)| {
            let content_id = part.content_id()?.trim();
            let content_id = content_id
                .strip_prefix('<')
                .and_then(|c| c.strip_suffix('>'))
                .unwrap_or(content_id)
                .trim();
            let data = part.decoded();
            let data = data.as_ref();
            if content_id.is_empty() || data.is_empty() || data.len() > MAX_BODY_PICTURE_BYTES {
                return None;
            }
            let content_type = picture_type(data)?;
            Some(InlinePart {
                content_id: content_id.to_owned(),
                index,
                data_url: format!("data:{content_type};base64,{}", base64_encode(data)),
                size: data.len(),
            })
        })
        .collect()
}

/// The type of a picture read from its first bytes: PNG, JPEG, GIF or WebP.
/// Anything else (SVG, HTML, a picture of another type) is `None`, whatever
/// the part declares.
#[must_use]
pub fn picture_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() > 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> shift & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Reads a `cid:` URL (RFC 2392): the Content-ID it names, percent-decoded.
fn cid_target(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.get(..4).filter(|p| p.eq_ignore_ascii_case("cid:"))?;
    let encoded = &url[rest.len()..];
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = encoded.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let id = String::from_utf8(out).ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Largest number of characters of a body kept for search.
const SEARCH_TEXT_LIMIT: usize = 100_000;

/// The plain text of a message's body for the search index: the text part,
/// or the HTML part converted to text, cut at [`SEARCH_TEXT_LIMIT`]
/// characters. Empty if the message cannot be parsed.
#[must_use]
pub fn search_text(raw: &[u8]) -> String {
    MessageParser::default()
        .parse(raw)
        .and_then(|m| {
            crate::charset::text_body(&m).map(|t| t.chars().take(SEARCH_TEXT_LIMIT).collect())
        })
        .unwrap_or_default()
}

fn addresses(list: Option<AddressList<'_>>) -> Vec<EmailAddress> {
    list.map(|list| {
        list.mailboxes()
            .filter_map(|m| {
                m.address().map(|email| EmailAddress {
                    name: m.name().map(str::to_owned),
                    email: email.to_owned(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Wraps sanitized HTML in a document with its own Content Security Policy.
#[must_use]
pub fn html_document(body: &str) -> String {
    html_document_with(body, false)
}

/// The frame's own style, before the message's: a message
/// that sets no font or margin of its own reads in the system sans-serif
/// font with a margin around it instead of the browser's serif font edge to
/// edge (design system, "Message list and reading pane").
///
/// Every selector but those of [`WRAP_GUARD`] is wrapped in `:where()`,
/// which has no specificity, so any rule of the message's own, even a bare
/// `body` or `*` selector, wins; inline styles win anyway. The fonts are local system fonts, so the
/// policy's `font-src data:` still blocks every font fetch.
///
/// A picture without a height of its own and outside tables is at most as
/// wide as the pane (card ux-136); the UI fits the others, which this rule
/// would squeeze or let a table shrink (`ui/src/lib/fitPictures.ts`).
///
/// It sets no `overscroll-behavior`: the frame is as tall as its message and
/// does not scroll vertically, and a contained overscroll on its root would
/// stop WebKit from passing a wheel over the frame on to the conversation
/// (architecture document, "Conversation view: one scroll").
pub const FRAME_STYLE: &str = frame_style!("24px 28px");

/// [`FRAME_STYLE`] with a smaller margin, for the composer's quote: its frame
/// already sits inside the composer's own padding (design system, "Message
/// list and reading pane"). Like the reading pane's, it sets no
/// `overscroll-behavior`.
pub const QUOTE_FRAME_STYLE: &str = frame_style!("12px 16px");

/// The part of the frame style that a message's ordinary rules and
/// attributes do not override (card ux-75): code and preformatted text wrap
/// inside the reading pane. A message's own `pre{white-space:pre}` or a
/// `nowrap` on `code` otherwise made the whole message wider than the pane,
/// so it had to be scrolled sideways. A message's own `!important` rule of
/// higher specificity, or an inline `!important`, still wins. `pre` keeps its
/// spaces and line breaks (`pre-wrap`) and breaks anywhere, which also
/// narrows a table cell holding a long preformatted line; a wide ASCII
/// drawing in `pre` now wraps instead of scrolling. `text-wrap-mode` lets
/// inline code wrap without changing how it collapses spaces, where the
/// engine knows the property (older WebKit ignores it, and `nowrap` code then
/// still overflows). Inline code breaks a long string only where it would
/// overflow (`break-word`, not `anywhere`): `anywhere` would let a table
/// shrink a column of short code until the code broke mid-word, so a long
/// unbreakable string of inline code in a table cell still widens the table.
///
/// The rule after that lets inline code break anywhere unless it sits in a
/// table cell that shares its row with another cell, which is where `anywhere`
/// let a table shrink the column (second fix of the card): a long string of
/// inline code in a single-cell table, a box newsletters use for a code or a
/// link, otherwise stretched every table around it, since `break-word` does
/// not lower a cell's minimum width. Code in a row of several cells keeps
/// `break-word` and can still widen its table.
///
/// The last two rules cover code that is not in `pre` or `code` (second fix
/// of the card): code copied from an editor such as Visual Studio Code
/// arrives as a `div` with an inline `white-space: pre` around coloured
/// `span`s. An element whose `style` attribute says `white-space: pre` wraps
/// as `pre` does, keeping its spaces, unless it is or sits in a table cell
/// that shares its row with another cell (a price or a time kept on one line
/// beside a description); a block whose `style` says `nowrap`
/// wraps normally, unless it sits in a table cell, where newsletters keep
/// short labels and prices on one line with it (a `nowrap` table cell or
/// inline element keeps it too). The attribute selectors match the
/// sanitizer's output, which writes declarations as `name:value` joined by
/// `;`. A `white-space` set by a class of the message's own sheet is not
/// matched; what is still wider than the pane scrolls sideways inside its
/// frame (`autoHeight.ts` in the UI).
///
/// It changes wrapping only: nothing is hidden, clipped or moved.
pub const WRAP_GUARD: &str = "pre{white-space:pre-wrap!important}\
pre{overflow-wrap:anywhere!important}\
pre,code,kbd,samp,tt{text-wrap-mode:wrap!important}\
code,kbd,samp,tt{overflow-wrap:break-word!important}\
:is(code,kbd,samp,tt):not(:is(td,th):not(:only-child) *){overflow-wrap:anywhere!important}\
:is([style*=\"white-space:pre;\" i],[style$=\"white-space:pre\" i]):not(:is(td,th):not(:only-child),:is(td,th):not(:only-child) *){white-space:pre-wrap!important;overflow-wrap:anywhere!important}\
:is(div,p,blockquote,li,dd,dt,center,section,article,header,footer,h1,h2,h3,h4,h5,h6):not(td *,th *)[style*=\"white-space:nowrap\" i]{white-space:normal!important}";

/// The frame style with a given body margin; one source for both variants.
/// It ends with [`WRAP_GUARD`]; keep the two literals in step.
macro_rules! frame_style {
    ($margin:literal) => {
        concat!(
            ":where(body){margin:",
            $margin,
            ";font-family:-apple-system,BlinkMacSystemFont,\"Segoe UI\",system-ui,sans-serif;\
font-size:14px;line-height:1.55;color:#13201e;overflow-wrap:break-word}\
:where(pre,blockquote){max-width:100%;box-sizing:border-box}\
:where(img:not([height],[style*=\"height\" i],td *,th *)){max-width:100%;height:auto}\
pre{white-space:pre-wrap!important}\
pre{overflow-wrap:anywhere!important}\
pre,code,kbd,samp,tt{text-wrap-mode:wrap!important}\
code,kbd,samp,tt{overflow-wrap:break-word!important}\
:is(code,kbd,samp,tt):not(:is(td,th):not(:only-child) *){overflow-wrap:anywhere!important}\
:is([style*=\"white-space:pre;\" i],[style$=\"white-space:pre\" i]):not(:is(td,th):not(:only-child),:is(td,th):not(:only-child) *){white-space:pre-wrap!important;overflow-wrap:anywhere!important}\
:is(div,p,blockquote,li,dd,dt,center,section,article,header,footer,h1,h2,h3,h4,h5,h6):not(td *,th *)[style*=\"white-space:nowrap\" i]{white-space:normal!important}"
        )
    };
}
use frame_style;

/// Like [`html_document`]; with `allow_images` the policy admits HTTPS images.
#[must_use]
pub fn html_document_with(body: &str, allow_images: bool) -> String {
    let csp = if allow_images {
        MESSAGE_CSP_IMAGES
    } else {
        MESSAGE_CSP
    };
    framed(body, csp, FRAME_STYLE)
}

/// Like [`html_document_with`], with [`QUOTE_FRAME_STYLE`]: the document of
/// the composer's quote frame. Unless `allow_images` (the reader allowed the
/// original's, D52), its policy admits no remote image and each remote
/// picture is replaced by a drawn box (card ux-134, D115). Its
/// links lead nowhere: the frame cannot show the warning before a
/// suspicious link (card ux-101), and the original is there to be read and
/// sent, not followed. What is sent keeps the addresses.
#[must_use]
pub fn quote_document(body: &str, allow_images: bool) -> String {
    let body = crate::links::inert(body);
    if allow_images {
        framed(&body, MESSAGE_CSP_IMAGES, QUOTE_FRAME_STYLE)
    } else {
        framed(
            &crate::compose::block_remote_pictures(&body),
            MESSAGE_CSP,
            QUOTE_FRAME_STYLE,
        )
    }
}

/// The frame's document. DNS prefetching is turned off so that the host
/// names of links in a message are not looked up before the user follows
/// one (WebKit and Chromium honour the header; whether WebKit prefetches in
/// a sandboxed `srcdoc` frame at all is unverified). The document sends no
/// `Referer` with the images the reader allowed: a `srcdoc` document takes
/// the page's referrer policy, not the frame's `referrerpolicy` attribute,
/// so it needs one of its own (checked in WebKit, card ux-45).
fn framed(body: &str, csp: &str, style: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"x-dns-prefetch-control\" content=\"off\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         <style>{style}</style>\
         </head><body>{body}</body></html>"
    )
}

/// Removes everything from an HTML body that could run code, fetch remote
/// content or leave the frame. Returns the clean HTML and the number of
/// remote references removed.
#[must_use]
pub fn sanitize_html(html: &str) -> (String, usize) {
    sanitize_html_with(html, false)
}

/// Like [`sanitize_html`]; with `allow_images` an `img` whose `src` is an
/// HTTPS URL is kept and not counted, and so is an `https:` image in a
/// background or list-style declaration. Plain HTTP images, other CSS
/// fetches and all other remote references are still removed. `cid:`
/// pictures are removed: only [`render_with`] knows the message's parts.
#[must_use]
pub fn sanitize_html_with(html: &str, allow_images: bool) -> (String, usize) {
    let clean = sanitize_message(html, allow_images, Vec::new(), None, false);
    (clean.html, clean.blocked)
}

/// The HTML body of a parsed message sanitized for the composer (card
/// ux-91, D89): the reading pane's rules with images allowed, so trackers
/// are removed and remote pictures keep an `https:` address to be sent
/// (card ux-134, D115); its `cid:` pictures as `data:` URLs within the
/// body's limits, as [`render`] shows them. The output is a fragment. It
/// is shown only through [`quote_document`], which blocks those pictures
/// unless the reader allowed them, or
/// [`crate::compose::sanitize_for_editor`].
#[must_use]
pub fn sanitize_original(message: &mail_parser::Message<'_>, html: &str) -> String {
    let parts = if contains_ignore_case(html, "cid:") {
        inline_parts(message)
    } else {
        Vec::new()
    };
    sanitize_message(html, true, parts, None, false).html
}

/// Like [`sanitize_html_with`], also returning the trackers removed (card
/// ux-60, D64).
#[must_use]
pub fn sanitize_html_reporting(
    html: &str,
    allow_images: bool,
) -> (String, usize, crate::trackers::TrackerReport) {
    let clean = sanitize_message(html, allow_images, Vec::new(), None, false);
    (clean.html, clean.blocked, clean.trackers)
}

/// Public mail providers: anyone can have an address there, so trusting
/// the whole domain for remote images would trust strangers (card ux-45,
/// D52). Exact domains here; families whose country variants share a name
/// (`gmx.de`, `yahoo.co.uk`) below. Not complete; it covers the large ones.
const PUBLIC_MAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "aol.com",
    "ymail.com",
    "proton.me",
    "protonmail.com",
    "protonmail.ch",
    "pm.me",
    "mail.ru",
    "bk.ru",
    "inbox.ru",
    "list.ru",
    "zoho.com",
    "zohomail.com",
    "mail.com",
    "gmx.net",
    "web.de",
    "fastmail.com",
    "tutanota.com",
    "tuta.io",
    "qq.com",
    "163.com",
    "126.com",
    "naver.com",
    "rediffmail.com",
];

/// Names whose domain is a public provider under any country ending.
const PUBLIC_MAIL_FAMILIES: &[&str] = &["gmx", "yandex", "yahoo", "hotmail", "outlook", "live"];

/// Whether `domain` belongs to a public mail provider, where "Always from
/// @domain" is not offered.
#[must_use]
pub fn is_public_mail_domain(domain: &str) -> bool {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if PUBLIC_MAIL_DOMAINS.contains(&domain.as_str()) {
        return true;
    }
    // `yahoo.com`, `yahoo.co.uk`, `outlook.com.vn`: the family's name, then
    // one or two short labels of a country or generic ending.
    let Some((name, ending)) = domain.split_once('.') else {
        return false;
    };
    let labels: Vec<&str> = ending.split('.').collect();
    PUBLIC_MAIL_FAMILIES.contains(&name)
        && (1..=2).contains(&labels.len())
        && labels
            .iter()
            .all(|l| (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()))
}

/// The result of sanitizing a message body.
struct Sanitized {
    html: String,
    blocked: usize,
    trackers: crate::trackers::TrackerReport,
    /// Attachment positions of the parts shown through `cid:` pictures.
    shown_parts: Vec<usize>,
    /// The web links, when they were classified.
    links: Vec<crate::links::MessageLink>,
}

/// Which `cid:` pictures have been resolved, and how many bytes all their
/// references hold together.
#[derive(Default)]
struct Resolved {
    parts: Vec<usize>,
    bytes: usize,
}

/// Sanitizes a body. With `links`, its web links are classified for a
/// message at that place and suspicious ones get a stand-in address (card
/// ux-101); without, as for the composer's copy of an original, the
/// addresses stay real. With `text_links`, addresses in the text become
/// links first (card ux-140), so they are classified too.
fn sanitize_message(
    html: &str,
    allow_images: bool,
    parts: Vec<InlinePart>,
    links: Option<crate::links::Placement>,
    text_links: bool,
) -> Sanitized {
    let blocked = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&blocked);
    // Trackers are removed in every mode and counted apart (card ux-60,
    // D64): pixels found by a first pass, and known tracking addresses.
    // `<image>` is parsed as `img`, so the gate looks for `<im` (qa review).
    // The tracker pass reads the same input as the main pass, so a source
    // value is the same string in both (qa review, card ux-105).
    let input = separate_removed_elements(html);
    let (styles, removed, sheet_trackers) = if contains_ignore_case(html, "<style") {
        style_blocks(html, allow_images)
    } else {
        (String::new(), 0, crate::trackers::TrackerReport::default())
    };
    // An image hidden or tiny by its own markup is not a pixel when a
    // mobile-width media rule of the sanitized style sheet can show it
    // (card ux-105, D101).
    let pixels = if contains_ignore_case(&input, "<im") {
        crate::trackers::pixel_sources(&input, crate::trackers::mobile_reveals(&styles))
    } else {
        HashSet::new()
    };
    let trackers: crate::trackers::SharedReport = Arc::default();
    let in_filter_trackers = Arc::clone(&trackers);
    let parts = Arc::new(parts);
    let resolved = Arc::new(Mutex::new(Resolved::default()));
    let in_filter = (Arc::clone(&parts), Arc::clone(&resolved));
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags(["font", "center"])
        // A full document's `<title>` names the page, not the message: its
        // text would otherwise show above the body (ammonia drops only the
        // tag).
        .add_clean_content_tags(["title"])
        // `noscript` is dropped with its content (card ux-105): the frame
        // runs no scripts, but the parser reads the content as text, so its
        // markup would show as source; it holds nothing a reader needs, and
        // in mail it mostly holds tracking pixels. Mail clients drop it too.
        .add_clean_content_tags(["noscript"])
        .add_generic_attributes([
            "style",
            "class",
            "align",
            "valign",
            "bgcolor",
            "color",
            "width",
            "height",
            "border",
            "cellpadding",
            "cellspacing",
            "face",
            "size",
            // Content the sender hid stays hidden (card ux-105).
            "hidden",
        ])
        // `data` is needed for inline images and `cid` for pictures of the
        // message itself; the filter below limits both to images and keeps
        // links to web and mail addresses.
        .url_schemes(HashSet::from(["http", "https", "mailto", "data", "cid"]))
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                ("img", "src") => {
                    let lower = value.trim_start().to_ascii_lowercase();
                    if lower.starts_with("cid:") {
                        let (parts, resolved) = &in_filter;
                        return resolve_cid(value, parts, resolved).map(Into::into);
                    }
                    if crate::trackers::is_remote(value)
                        && (pixels.contains(value.trim())
                            || crate::trackers::is_known_tracker(value))
                    {
                        crate::trackers::add_shared(&in_filter_trackers, value);
                        return None;
                    }
                    if lower.starts_with("data:image/") {
                        return Some(value.into());
                    }
                    // Without the white space a browser ignores, so what
                    // reads the address later finds its scheme.
                    let address = value.trim();
                    // Upgraded, never loaded over plain HTTP (D52).
                    let address = crate::trackers::upgraded(address)
                        .or_else(|| lower.starts_with("https://").then(|| address.to_owned()))
                        .filter(|a| allow_images && !crate::trackers::has_user_information(a));
                    if let Some(address) = address {
                        Some(address.into())
                    } else {
                        counter.fetch_add(1, Ordering::Relaxed);
                        None
                    }
                }
                // `cite` is a URL too: the same filter, so no script URL
                // survives in it (card ux-105).
                (_, "href" | "cite") => {
                    let lower = value.trim_start().to_ascii_lowercase();
                    if lower.starts_with("http:") || lower.starts_with("https:") {
                        // Serialized as the browser will read it, so the
                        // check of card ux-101 sees what opens (D97).
                        crate::links::canonical_web_href(value).map(Into::into)
                    } else {
                        (lower.starts_with("mailto:") || lower.starts_with('#'))
                            .then(|| value.into())
                    }
                }
                (_, "style") => {
                    let (kept, removed, found) =
                        crate::css::sanitize_declarations_reporting(value, allow_images);
                    counter.fetch_add(removed, Ordering::Relaxed);
                    in_filter_trackers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .merge(found);
                    kept.map(Into::into)
                }
                _ => Some(value.into()),
            },
        );
    let mut body = builder.clean(&input).to_string();
    if text_links {
        body = crate::autolink::wrap(&body);
    }
    let (body, links) = match links {
        Some(place) if contains_ignore_case(&body, "href") => crate::links::rewrite(&body, place),
        _ => (body, Vec::new()),
    };
    let html = if styles.is_empty() {
        body
    } else {
        // Nothing in `styles` can close the element: the CSS sanitizer
        // never writes `<`.
        format!(
            "<style>{styles}</style><div class=\"{}\">{body}</div>",
            crate::css::SCOPE_CLASS
        )
    };
    let shown_parts = std::mem::take(
        &mut resolved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .parts,
    );
    // The style sheet comes first in the document.
    let mut found = sheet_trackers;
    found.merge(std::mem::take(
        &mut *trackers.lock().unwrap_or_else(PoisonError::into_inner),
    ));
    Sanitized {
        html,
        blocked: blocked.load(Ordering::Relaxed) + removed,
        trackers: found,
        shown_parts,
        links,
    }
}

/// Elements the sanitizer removes, keeping their text, that a browser lays
/// out as blocks or boxes of their own, so the text on either side of them
/// reads as separate words: form controls, `marquee` and the block
/// elements outside the allow-list. Removing such a tag must not glue
/// `One</option><option>Two` into one word (card ux-105).
const SEPARATING_ELEMENTS: &[&str] = &[
    "address", "button", "datalist", "dialog", "dir", "fieldset", "form", "input", "legend",
    "main", "marquee", "menu", "meter", "optgroup", "option", "output", "progress", "search",
    "section", "select", "textarea",
];

/// Elements whose content the HTML parser reads as raw text: no tag
/// inside them is markup.
const RAW_TEXT_ELEMENTS: &[&str] = &[
    "script",
    "style",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "noscript",
    "title",
    "textarea",
    "plaintext",
];

/// `html` with a space where a [`SEPARATING_ELEMENTS`] tag stood between
/// two word characters of text, so the words stay apart once the tag is
/// removed (`One</option><option>Two`, `end</marquee>Next`). The space goes
/// right before the next text character, never inside a tag, a comment or
/// raw text, and never before punctuation or existing white space. A space
/// is never markup, and the result is sanitized like any other input, so
/// this changes which text is shown, never what is allowed.
fn separate_removed_elements(html: &str) -> std::borrow::Cow<'_, str> {
    if !SEPARATING_ELEMENTS
        .iter()
        .any(|e| contains_ignore_case(html, e))
    {
        return std::borrow::Cow::Borrowed(html);
    }
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len() + 64);
    let mut copied = 0;
    // Whether the last text character was a word character, and whether a
    // separating tag came after it.
    let mut word_before = false;
    let mut pending = false;
    let mut i = 0;
    let mut raw_until: Option<String> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'<' {
            if let Some(close) = &raw_until {
                if bytes[i..]
                    .get(..close.len())
                    .is_some_and(|r| r.eq_ignore_ascii_case(close.as_bytes()))
                {
                    raw_until = None;
                } else {
                    // A `<` inside raw text; `textarea` text is shown.
                    word_before = false;
                    pending = false;
                    i += 1;
                    continue;
                }
            }
            let rest = &html[i..];
            if rest.starts_with("<!--") {
                // `<!-->` and `<!--->` end at once, as in the tokenizer.
                i += rest[2..].find("-->").map_or(rest.len(), |e| e + 5);
                continue;
            }
            let next = bytes.get(i + 1).copied().unwrap_or(0);
            if !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
                // Not a tag: a literal `<`, which is text.
                word_before = false;
                pending = false;
                i += 1;
                continue;
            }
            let closing = next == b'/';
            let name_start = i + 1 + usize::from(closing);
            let name_len = bytes[name_start..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric())
                .count();
            let name = &html[name_start..name_start + name_len];
            // The end of the tag, past quoted attribute values.
            let mut j = name_start + name_len;
            let mut quote = None;
            while j < bytes.len() {
                match (quote, bytes[j]) {
                    (None, q @ (b'"' | b'\'')) => quote = Some(q),
                    (Some(q), c) if c == q => quote = None,
                    (None, b'>') => break,
                    _ => {}
                }
                j += 1;
            }
            i = (j + 1).min(bytes.len());
            if name_len > 0
                && SEPARATING_ELEMENTS
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(name))
            {
                pending = true;
            }
            if !closing
                && RAW_TEXT_ELEMENTS
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(name))
            {
                raw_until = Some(format!("</{name}"));
            }
            continue;
        }
        let in_raw = raw_until
            .as_deref()
            .is_some_and(|c| !c.eq_ignore_ascii_case("</textarea"));
        if in_raw {
            i += 1;
            continue;
        }
        let Some(c) = html[i..].chars().next() else {
            break;
        };
        let word = c.is_alphanumeric() || c == '&';
        if pending && word_before && word {
            out.push_str(&html[copied..i]);
            out.push(' ');
            copied = i;
        }
        pending = false;
        word_before = word;
        i += c.len_utf8();
    }
    if copied == 0 {
        return std::borrow::Cow::Borrowed(html);
    }
    out.push_str(&html[copied..]);
    std::borrow::Cow::Owned(out)
}

/// The `data:` URL for a `cid:` source, within the total size of pictures
/// one body may show; `None` for an unknown id or one over the limit.
fn resolve_cid(value: &str, parts: &[InlinePart], resolved: &Mutex<Resolved>) -> Option<String> {
    let id = cid_target(value)?;
    let part = parts.iter().find(|p| p.content_id == id).or_else(|| {
        parts
            .iter()
            .find(|p| p.content_id.eq_ignore_ascii_case(&id))
    })?;
    let mut resolved = resolved.lock().unwrap_or_else(PoisonError::into_inner);
    // Every reference writes a full copy of the picture into the document,
    // so every reference counts towards the total, not every part.
    if resolved.bytes + part.size > MAX_BODY_PICTURES_TOTAL {
        return None;
    }
    resolved.bytes += part.size;
    if !resolved.parts.contains(&part.index) {
        resolved.parts.push(part.index);
    }
    Some(part.data_url.clone())
}

/// The `<style>` blocks of a message, sanitized and scoped as one style
/// sheet, and the number of remote references removed from them.
///
/// A second pass of `ammonia` keeps only `style` elements, without
/// attributes, and escapes all other text, so every `<style>` and
/// `</style>` in its output is an element boundary, and the text between
/// them is the raw content of a block.
fn style_blocks(html: &str, allow_images: bool) -> (String, usize, crate::trackers::TrackerReport) {
    let only_styles = ammonia::Builder::empty()
        .tags(HashSet::from(["style"]))
        .clean_content_tags(HashSet::new())
        .strip_comments(true)
        .clean(html)
        .to_string();
    let mut sheet = String::new();
    let mut rest = only_styles.as_str();
    while let Some(start) = rest.find("<style>") {
        let after = &rest[start + "<style>".len()..];
        let Some(end) = after.find("</style>") else {
            break;
        };
        sheet.push_str(&after[..end]);
        sheet.push('\n');
        rest = &after[end + "</style>".len()..];
    }
    crate::css::sanitize_style_sheet_reporting(&sheet, allow_images)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_title_of_a_full_document_is_not_shown() {
        let (clean, _) = sanitize_html(
            "<html><head><title>Newsletter title</title></head>\
             <body><p>Body text</p></body></html>",
        );
        assert!(!clean.contains("Newsletter title"), "{clean}");
        assert!(clean.contains("Body text"), "{clean}");
    }

    #[test]
    fn the_answered_message_is_named_only_without_doubt() {
        let ids = |h: &str| answered(format!("{h}\r\nHi\r\n").as_bytes());
        let some = |v: &[&str]| Some(v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            ids("In-Reply-To: <a@x.test>\r\nReferences: <b@x.test>\r\n"),
            some(&["a@x.test"])
        );
        assert_eq!(
            ids("Subject: Fwd: Hi\r\nReferences: <b@x.test> <c@x.test>\r\n"),
            some(&["c@x.test"])
        );
        assert_eq!(
            ids("Subject: FW: Hi\r\nReferences: <c@x.test>\r\n"),
            some(&["c@x.test"])
        );
        // A reply without In-Reply-To answers a message without an id; its
        // References are that message's own (RFC 5322, 3.6.4).
        assert_eq!(
            ids("Subject: Re: Fwd: Hi\r\nReferences: <c@x.test>\r\n"),
            None
        );
        assert_eq!(ids("Subject: Hi\r\n"), None);
        assert_eq!(ids("In-Reply-To: <a b@x.test>\r\n"), None);
    }

    #[test]
    fn identity_reads_the_message_id_and_date() {
        let raw = b"Message-ID: <abc@example.test>\r\nDate: Tue, 22 Nov 2026 09:05:00 +0000\r\nSubject: x\r\n\r\nbody";
        let (id, date) = identity(raw);
        assert_eq!(id.as_deref(), Some("abc@example.test"));
        assert_eq!(date, Some(1_795_338_300));
        assert_eq!(identity(b"Subject: x\r\n\r\nbody"), (None, None));
    }

    use super::*;

    const HOSTILE: &str = "<html><head><script>document.title='x'</script>\
        <style>body{background:url(https://tracker.example.net/bg.png)}</style></head>\
        <body><h1 style=\"color:#0645ad\">Title</h1>\
        <img src=\"https://images.example.com/banner.png\" alt=\"banner\">\
        <p onclick=\"alert(1)\">Click</p>\
        <a href=\"https://www.example.org/more\">ok</a> <a href=\"javascript:alert(2)\">bad</a>\
        <table style=\"background-image:url('https://tracker.example.net/t.png')\"><tr><td>1</td></tr></table>\
        <iframe src=\"https://www.example.com/embed\"></iframe>\
        <form action=\"https://www.example.com/steal\"><input name=\"p\"></form>\
        <svg onload=\"alert(3)\"><circle r=\"5\"/></svg>\
        <img src=\"data:image/gif;base64,R0lGODlhAQABAAAAACw=\" alt=\"inline\">\
        <img src=\"cid:part1@example.test\">\
        </body></html>";

    const TRACKED: &str = "<style>p{background:url(https://mailtrack.io/s.png)}</style>\
        <p style=\"background-image:url('https://u1.ct.sendgrid.net/wf/open?upn=a')\">Hello</p>\
        <img src=\"https://img.example.test/banner.png\" width=\"600\" height=\"200\">\
        <img src=\"https://img.example.test/rule.png\" width=\"600\" height=\"1\">\
        <img src=\"http://open.example.test/o.gif\" width=\"1\" height=\"1\">\
        <img src=\"https://hidden.example.test/h.gif\" style=\"display:none\">\
        <img src=\"https://t.yesware.com/t/abc.png\" width=\"300\" height=\"100\">\
        <img src=\"https://open.example.test/o2.gif\" width=1>\
        <image src=\"https://open.example.test/o3.gif\" width=1 height=1>";

    /// Mobile-only images (card ux-105, D101): hidden by their own style,
    /// shown by a `max-width` media rule of the message's style sheet.
    const MOBILE_ONLY: &str = "<html><head><style>\
        @media screen and (max-width:480px){\
          .em_mobile{display:block !important}\
          .em_wrapper{width:100% !important}}\
        </style></head><body>\
        <img class=\"em_mobile em_wrapper\" src=\"https://images.example.test/m.png\" \
          style=\"display:none\" width=\"0\" alt=\"Mobile banner\">\
        <img class=\"em_mobile em_wrapper\" src=\"https://mailtrack.io/m.png\" \
          style=\"display:none\" width=\"0\">\
        <img class=\"em_mobile\" src=\"https://images.example.test/p.gif\" \
          style=\"display:none\" width=\"1\" height=\"1\">\
        </body></html>";

    #[test]
    fn mobile_only_images_follow_the_remote_image_policy() {
        let (clean, blocked, trackers) = sanitize_html_reporting(MOBILE_ONLY, true);
        assert!(
            clean.contains("src=\"https://images.example.test/m.png\""),
            "{clean}"
        );
        // The known tracking host and the pixel whose size is never reset
        // stay trackers, also with images allowed.
        assert!(!clean.contains("mailtrack.io"), "{clean}");
        assert!(!clean.contains("p.gif"), "{clean}");
        assert_eq!(trackers.count, 2);
        assert_eq!(blocked, 0);
        // With images blocked, the mobile image is blocked remote content,
        // so Show images is offered for it.
        let (clean, blocked, trackers) = sanitize_html_reporting(MOBILE_ONLY, false);
        assert!(!clean.contains("images.example.test/m.png"), "{clean}");
        assert_eq!(blocked, 1);
        assert_eq!(trackers.count, 2);
    }

    #[test]
    fn mobile_rules_are_read_from_the_sanitized_style_sheet() {
        // A rule in a comment, one nested in a second `@media` level and one
        // with a selector the CSS sanitizer does not keep show nothing.
        for sheet in [
            "/* @media (max-width:480px){.m{display:block !important}} */",
            "@media screen{@media (max-width:480px){.m{display:block !important}}}",
            "@media (max-width:480px){.m\\,x{display:block !important}}",
        ] {
            let html = format!(
                "<style>{sheet}</style><img class=\"m\" \
                 src=\"https://images.example.test/h.gif\" style=\"display:none\">"
            );
            let (clean, _, trackers) = sanitize_html_reporting(&html, true);
            assert!(!clean.contains("h.gif"), "{sheet}: {clean}");
            assert_eq!(trackers.count, 1, "{sheet}");
        }
    }

    #[test]
    fn trackers_are_removed_in_every_mode_and_counted_apart() {
        for allow in [false, true] {
            let (clean, blocked, trackers) = sanitize_html_reporting(TRACKED, allow);
            for gone in [
                "mailtrack.io",
                "sendgrid.net",
                "open.example.test",
                "hidden.example.test",
                "yesware.com",
            ] {
                assert!(!clean.contains(gone), "{gone} survived ({allow}): {clean}");
            }
            assert_eq!(trackers.count, 7, "{allow}");
            assert_eq!(
                trackers.hosts,
                vec![
                    "mailtrack.io",
                    "u1.ct.sendgrid.net",
                    "open.example.test",
                    "hidden.example.test",
                    "t.yesware.com",
                ],
                "{allow}"
            );
            assert_eq!(trackers.host_total, 5);
            if allow {
                // The ordinary pictures, the 600 x 1 rule among them, load.
                assert!(
                    clean.contains("https://img.example.test/banner.png"),
                    "{clean}"
                );
                assert!(
                    clean.contains("https://img.example.test/rule.png"),
                    "{clean}"
                );
                assert_eq!(blocked, 0);
            } else {
                assert!(!clean.contains("img.example.test"), "{clean}");
                // Only the two ordinary pictures count as blocked.
                assert_eq!(blocked, 2);
            }
        }
    }

    #[test]
    fn suspicious_links_get_a_stand_in_address_where_the_message_is() {
        use crate::links::{LinkReason, Placement};
        let raw = raw("Content-Type: text/html; charset=utf-8\r\n\r\n\
             <p><a href=\"HTTPS://Login.Example.NET/s\">billing.example.com</a> \
             <a href=\"https://example.com/news\">News</a> \
             <a href=\"https://nomailer-link.invalid/0123456789abcdef\">forged</a></p>\r\n");
        let inbox = render(&raw);
        let html = inbox.html.unwrap_or_default();
        assert!(!html.contains("login.example.net"), "{html}");
        assert!(!html.contains("0123456789abcdef"), "{html}");
        assert!(html.contains("href=\"https://example.com/news\""), "{html}");
        assert_eq!(inbox.links.len(), 2);
        assert_eq!(inbox.links[0].url, "https://login.example.net/s");
        assert_eq!(inbox.links[0].reasons, [LinkReason::TextMismatch]);
        assert!(html.contains(&inbox.links[0].href));
        let junk = render_in(
            &raw,
            false,
            Placement {
                junk: true,
                own: false,
            },
        );
        let html = junk.html.unwrap_or_default();
        assert!(!html.contains("https://example.com/news"), "{html}");
        assert_eq!(junk.links[1].reasons, [LinkReason::Junk]);
        let sent = render_in(
            &raw,
            false,
            Placement {
                junk: false,
                own: true,
            },
        );
        assert!(sent.links.iter().all(|l| !l.suspicious()));
        assert!(
            sent.html
                .unwrap_or_default()
                .contains("href=\"https://login.example.net/s\"")
        );
    }

    #[test]
    fn a_message_with_only_trackers_reports_them() {
        let raw = raw("Content-Type: text/html; charset=utf-8\r\n\r\n\
             <p>Hi</p><img src=\"https://open.example.test/o.gif\" width=\"1\" height=\"1\">\r\n");
        let message = render(&raw);
        assert_eq!(message.blocked_remote, 0);
        assert_eq!(message.trackers.count, 1);
        assert_eq!(message.trackers.hosts, vec!["open.example.test"]);
        let allowed = render_with(&raw, true);
        assert!(
            !allowed
                .html
                .unwrap_or_default()
                .contains("open.example.test")
        );
        assert_eq!(allowed.trackers.count, 1);
    }

    #[test]
    fn sanitizer_removes_active_and_remote_content() {
        let (clean, blocked) = sanitize_html(HOSTILE);
        let lower = clean.to_ascii_lowercase();
        for forbidden in [
            "<script",
            "document.title",
            "<style",
            "onclick",
            "onload",
            "javascript:",
            "<iframe",
            "<form",
            "<input",
            "<svg",
            "url(",
            "images.example.com",
            "tracker.example.net",
            "cid:",
        ] {
            assert!(!lower.contains(forbidden), "{forbidden} survived: {clean}");
        }
        assert!(clean.contains("style=\"color:#0645ad\""), "{clean}");
        assert!(
            clean.contains("href=\"https://www.example.org/more\""),
            "{clean}"
        );
        assert!(clean.contains("src=\"data:image/gif;base64,"), "{clean}");
        assert!(clean.contains("rel=\"noopener noreferrer\""), "{clean}");
        // One remote image, one style attribute url() and the style block's
        // url(). The cid: image names no part here, so it is removed and,
        // being local, not counted.
        assert_eq!(blocked, 3);
    }

    #[test]
    fn escaped_and_other_css_fetches_are_caught() {
        for style in [
            r"background:u\72l(https://t.example.net/x)",
            r"background:\75rl('https://t.example.net/x')",
            "background:image('https://e.example.net/x')",
            "content:src('https://e.example.net')",
            "background:-webkit-cross-fade(url(a),url(b),50%)",
        ] {
            let (clean, blocked) = sanitize_html(&format!("<p style=\"{style}\">x</p>"));
            assert!(!clean.contains("style="), "{style} survived: {clean}");
            assert_eq!(blocked, 1, "{style}");
        }
    }

    #[test]
    fn mixed_case_schemes_are_caught() {
        let (clean, blocked) = sanitize_html(
            "<img SRC=\"HTTPS://images.example.com/a.png\"><a href=\" JavaScript:alert(1)\">x</a>\
             <p style=\"BACKGROUND: URL(https://t.example.net/x)\">y</p>",
        );
        let lower = clean.to_ascii_lowercase();
        assert!(
            !lower.contains("example.com")
                && !lower.contains("javascript")
                && !lower.contains("url("),
            "{clean}"
        );
        assert_eq!(blocked, 2);
    }

    fn raw(parts: &str) -> Vec<u8> {
        format!(
            "From: \"Carol Jones\" <carol@example.org>\r\nTo: alice@example.test\r\n\
             Cc: Bob <bob@example.net>\r\nSubject: Hello\r\n\
             Date: Fri, 20 Nov 2026 09:00:00 +0000\r\nMIME-Version: 1.0\r\n{parts}"
        )
        .into_bytes()
    }

    #[test]
    fn html_message_is_sanitized_into_a_locked_document() {
        let message = render(&raw(&format!(
            "Content-Type: multipart/alternative; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPlain body\r\n\
             --b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{HOSTILE}\r\n--b--\r\n"
        )));
        assert_eq!(message.subject.as_deref(), Some("Hello"));
        assert_eq!(message.from[0].name.as_deref(), Some("Carol Jones"));
        assert_eq!(message.from[0].email, "carol@example.org");
        assert_eq!(message.to[0].email, "alice@example.test");
        assert_eq!(message.cc[0].email, "bob@example.net");
        assert_eq!(message.date, Some(1_795_165_200));
        assert_eq!(message.text.as_deref().map(str::trim), Some("Plain body"));
        let html = message.html.unwrap();
        assert!(html.contains(MESSAGE_CSP));
        assert!(html.contains(&format!("<style>{FRAME_STYLE}</style>")));
        assert!(!html.to_ascii_lowercase().contains("<script"));
        assert_eq!(message.blocked_remote, 3);
    }

    #[test]
    fn frame_style_sets_a_font_and_margin_that_the_message_overrides() {
        // F21: a message without fonts reads in sans-serif with a margin.
        assert!(FRAME_STYLE.contains("sans-serif"));
        assert!(FRAME_STYLE.contains("margin:24px 28px"));
        // Zero specificity, so a message's own `body` rule always wins.
        assert!(FRAME_STYLE.contains(":where(body)"));
        assert!(!FRAME_STYLE.contains("}body"));
        // The only `!important` rules are the wrapping guard of ux-75.
        let rest = FRAME_STYLE.replace(WRAP_GUARD, "");
        assert!(!rest.contains("!important"), "{rest}");
        // Nothing that could fetch: no URLs, imports or font faces.
        for remote in REMOTE_CSS {
            assert!(!FRAME_STYLE.to_ascii_lowercase().contains(remote));
        }
        assert!(!FRAME_STYLE.contains("@font-face"));
        // A wheel over the frame scrolls the conversation (ux-04).
        assert!(!FRAME_STYLE.contains("overscroll-behavior"));
        // The frame's style comes before the message, so the message's own
        // `<style>` follows it in document order and wins at equal weight.
        let html = html_document("<style>body{font-family:Georgia}</style><p>Hi</p>");
        let frame = html.find(FRAME_STYLE).unwrap();
        let own = html.find("font-family:Georgia").unwrap();
        assert!(frame < own);
        assert!(html.contains(MESSAGE_CSP));
    }

    /// ux-75: code and preformatted text wrap inside the reading pane, also
    /// when the message's own style or attribute says `white-space: pre` or
    /// `nowrap`, and quotes never get wider than their container. Layout is
    /// measured in WebKit by `ui/e2e/ux-75.spec.ts` and in WKWebView by the
    /// shell checks; this pins the rules both rely on.
    #[test]
    fn frame_style_keeps_code_and_quotes_inside_the_pane() {
        for style in [FRAME_STYLE, QUOTE_FRAME_STYLE] {
            assert!(style.ends_with(WRAP_GUARD), "{style}");
            assert!(style.contains(":where(pre,blockquote){max-width:100%;box-sizing:border-box}"));
        }
        // Wrapping only: the guard never hides, clips or moves content and
        // never fetches.
        assert!(WRAP_GUARD.starts_with("pre{white-space:pre-wrap!important}"));
        assert!(WRAP_GUARD.contains("pre{overflow-wrap:anywhere!important}"));
        assert!(WRAP_GUARD.contains("pre,code,kbd,samp,tt{text-wrap-mode:wrap!important}"));
        // Inline code never breaks mid-word just because a table column
        // could be narrower (qa of ux-75).
        assert!(WRAP_GUARD.contains("code,kbd,samp,tt{overflow-wrap:break-word!important}"));
        assert!(!WRAP_GUARD.contains("code,kbd,samp,tt{overflow-wrap:anywhere"));
        // A long string of inline code breaks anywhere, unless it shares a
        // table row with another cell (second fix of ux-75).
        assert!(WRAP_GUARD.contains(
            ":is(code,kbd,samp,tt):not(:is(td,th):not(:only-child) *){overflow-wrap:anywhere!important}"
        ));
        // Code pasted from an editor: a `style` attribute with
        // `white-space: pre`, as the sanitizer writes it, wraps like `pre`;
        // a `nowrap` block wraps unless it is in a table cell.
        assert!(WRAP_GUARD.contains(
            ":is([style*=\"white-space:pre;\" i],[style$=\"white-space:pre\" i]):not(:is(td,th):not(:only-child),:is(td,th):not(:only-child) *){white-space:pre-wrap!important;"
        ));
        assert!(WRAP_GUARD.contains(
            ":not(td *,th *)[style*=\"white-space:nowrap\" i]{white-space:normal!important}"
        ));
        for (input, written) in [
            (
                "<div style=\"color: #cccccc;font-family: Menlo, monospace;white-space: pre;\">x</div>",
                "white-space:pre\"",
            ),
            (
                "<span style=\"white-space: pre; color: red\">x</span>",
                "white-space:pre;",
            ),
            (
                "<div style=\"WHITE-SPACE: nowrap\">x</div>",
                "white-space:nowrap",
            ),
        ] {
            let (clean, _) = sanitize_html(input);
            assert!(clean.contains(written), "{clean}");
        }
        for property in [
            "display",
            "overflow:",
            "position",
            "visibility",
            "content",
            "url(",
        ] {
            assert!(!WRAP_GUARD.contains(property), "{property}");
        }
        // The message's sheet that forces long lines is kept (scoped), so the
        // guard is what keeps the line inside the pane.
        let (clean, _) = sanitize_html(
            "<style>pre{white-space:pre}</style><blockquote type=\"cite\"><pre>x</pre></blockquote>",
        );
        assert!(clean.contains(".nm-mail pre{white-space:pre}"), "{clean}");
        assert!(clean.contains("<blockquote"), "{clean}");
    }

    #[test]
    fn quote_frame_style_differs_only_in_its_margin() {
        // ux-08: the quote sits inside the composer's padding.
        assert!(QUOTE_FRAME_STYLE.contains("margin:12px 16px"));
        assert!(!QUOTE_FRAME_STYLE.contains("24px 28px"));
        assert_eq!(
            QUOTE_FRAME_STYLE.replace("12px 16px", "24px 28px"),
            FRAME_STYLE
        );
        assert!(QUOTE_FRAME_STYLE.contains(":where(body)"));
        assert!(!QUOTE_FRAME_STYLE.contains("overscroll-behavior"));
        assert!(
            !QUOTE_FRAME_STYLE
                .replace(WRAP_GUARD, "")
                .contains("!important")
        );
    }

    #[test]
    fn frames_turn_off_dns_prefetching_before_any_content() {
        for html in [
            html_document("<a href=\"https://tracker.example.test/\">x</a>"),
            html_document_with("<p>x</p>", true),
            quote_document("<p>x</p>", false),
        ] {
            let off = html
                .find("<meta http-equiv=\"x-dns-prefetch-control\" content=\"off\">")
                .expect("prefetch control");
            assert!(off < html.find("<body>").unwrap());
        }
    }

    /// The frame's `referrerpolicy` attribute does not reach a `srcdoc`
    /// document, which inherits the page's policy: without its own policy
    /// every allowed image told the image's host the page's address
    /// (card ux-45, seen in WebKit).
    #[test]
    fn frames_send_no_referrer_with_allowed_images() {
        for html in [
            html_document("<p>x</p>"),
            html_document_with("<img src=\"https://images.example.com/a.png\">", true),
            quote_document("<p>x</p>", false),
        ] {
            let meta = html
                .find("<meta name=\"referrer\" content=\"no-referrer\">")
                .expect("referrer policy");
            assert!(meta < html.find("<body>").unwrap());
        }
    }

    /// Allowed `http:` and protocol-relative sources are rewritten to
    /// `https:` (D52): `//host` would resolve against the page's scheme,
    /// which is never `https:` in the app, and the frame's policy admits
    /// `https:` images only. Card ux-45: one cause of a "Show images" that
    /// seemed to do nothing.
    #[test]
    fn allowed_http_and_protocol_relative_images_are_upgraded() {
        let html = "<img src=\"//images.example.com/a.png\">\
                    <img src=\" HTTP://images.example.com/b.png\">\
                    <img src=\"ftp://images.example.com/c.png\">";
        let (clean, blocked) = sanitize_html_with(html, true);
        assert!(
            clean.contains("src=\"https://images.example.com/a.png\""),
            "{clean}"
        );
        assert!(
            clean.contains("src=\"https://images.example.com/b.png\""),
            "{clean}"
        );
        assert!(
            !clean.contains("http://") && !clean.contains("ftp:"),
            "{clean}"
        );
        assert_eq!(blocked, 0);
        // Blocked, the two web images are removed and counted (ftp: never is).
        let (clean, blocked) = sanitize_html_with(html, false);
        assert!(!clean.contains("images.example.com"), "{clean}");
        assert_eq!(blocked, 2);
    }

    #[test]
    fn public_mail_domains_are_recognised() {
        for d in [
            "gmail.com",
            "GoogleMail.com",
            "outlook.com",
            "hotmail.co.uk",
            "live.fr",
            "yahoo.com.vn",
            "icloud.com",
            "proton.me",
            "gmx.de",
            "yandex.ru",
            "mail.ru",
            "zoho.com",
        ] {
            assert!(is_public_mail_domain(d), "{d}");
        }
        for d in [
            "example.test",
            "news.example.com",
            "outlook.example.com",
            "mail.example.org",
            "gmail.com.example.net",
            "yahoo",
            "",
        ] {
            assert!(!is_public_mail_domain(d), "{d}");
        }
    }

    #[test]
    fn links_of_the_quote_frame_lead_nowhere() {
        // The composer's read-only original cannot show the warning of card
        // ux-101, so its links do not navigate at all.
        let body = sanitize_html(
            "<p><a href=\"https://login.example.net/\">billing.example.com</a> \
             <a href=\"https://example.com/\">News</a></p>",
        )
        .0;
        assert!(
            body.contains("href=\"https://login.example.net/\""),
            "{body}"
        );
        let html = quote_document(&body, false);
        assert!(!html.contains("href"), "{html}");
        assert!(html.contains("billing.example.com") && html.contains("News"));
    }

    #[test]
    fn quote_document_loads_remote_pictures_only_when_allowed() {
        let body = "<p style=\"background:url(https://img.example.test/bg.png)\">x</p>\
             <img src=\"https://img.example.test/a.png\">";
        let blocked = quote_document(body, false);
        assert!(blocked.contains(MESSAGE_CSP));
        assert!(!blocked.contains("img.example.test/a.png"), "{blocked}");
        let allowed = quote_document(body, true);
        assert!(allowed.contains(MESSAGE_CSP_IMAGES));
        assert!(allowed.contains("src=\"https://img.example.test/a.png\""));
        assert!(allowed.contains("content=\"no-referrer\""));
    }

    #[test]
    fn quote_document_uses_the_quote_style_and_the_strict_policy() {
        let html = quote_document("<style>body{margin:0}</style><p>Quoted</p>", false);
        assert!(html.contains(&format!("<style>{QUOTE_FRAME_STYLE}</style>")));
        assert!(!html.contains(FRAME_STYLE));
        assert!(html.contains(MESSAGE_CSP));
        assert!(!html.contains(MESSAGE_CSP_IMAGES));
        // The quote's own style still follows, and wins.
        let frame = html.find(QUOTE_FRAME_STYLE).unwrap();
        assert!(frame < html.find("body{margin:0}").unwrap());
    }

    #[test]
    fn plain_text_message_has_no_html() {
        let message = render(&raw("Content-Type: text/plain\r\n\r\n<b>not html</b>\r\n"));
        assert_eq!(message.html, None);
        assert_eq!(
            message.text.as_deref().map(str::trim),
            Some("<b>not html</b>")
        );
    }

    #[test]
    fn unparsable_input_yields_an_empty_message() {
        let message = render(b"");
        assert_eq!(message.text, None);
        assert_eq!(message.html, None);
    }

    #[test]
    fn remote_images_are_blocked_unless_allowed() {
        let html = "<p>x</p><img src=\"https://images.example.com/a.png\">\
                    <img src=\"http://images.example.com/b.png\">\
                    <p style=\"background:url(https://t.example.net/x)\">y</p>";
        let (clean, blocked) = sanitize_html(html);
        assert!(!clean.contains("example.com"), "{clean}");
        assert_eq!(blocked, 3);
        // The default entry points never admit remote images.
        assert_eq!(sanitize_html_with(html, false).0, clean);

        let (clean, blocked) = sanitize_html_with(html, true);
        assert!(
            clean.contains("src=\"https://images.example.com/a.png\""),
            "{clean}"
        );
        assert!(!clean.contains("http://"), "{clean}");
        // Plain HTTP is upgraded to HTTPS (D52).
        assert!(
            clean.contains("src=\"https://images.example.com/b.png\""),
            "{clean}"
        );
        // An https: background is an image, so it is kept too (p4-18).
        assert!(
            clean.contains("background:url(https://t.example.net/x)"),
            "{clean}"
        );
        // Nothing is left blocked.
        assert_eq!(blocked, 0);
    }

    #[test]
    fn the_document_policy_follows_the_decision() {
        let raw = raw("Content-Type: text/html; charset=utf-8\r\n\r\n\
             <img src=\"https://images.example.com/a.png\">\r\n");
        let blocked = render(&raw);
        assert_eq!(blocked.blocked_remote, 1);
        let html = blocked.html.unwrap();
        assert!(html.contains(MESSAGE_CSP) && !html.contains("images.example.com"));
        assert!(!html.contains("https:;"));

        let allowed = render_with(&raw, true);
        assert_eq!(allowed.blocked_remote, 0);
        let html = allowed.html.unwrap();
        assert!(html.contains(MESSAGE_CSP_IMAGES) && html.contains("images.example.com"));
        // Nothing else is opened up.
        assert!(MESSAGE_CSP_IMAGES.contains("default-src 'none'"));
        assert!(MESSAGE_CSP_IMAGES.contains("font-src data:"));
    }

    #[test]
    fn style_attributes_lose_only_their_bad_declarations() {
        let (clean, blocked) = sanitize_html(
            "<p style=\"color:red; background:url(https://t.example.net/x); position:fixed\">x</p>",
        );
        assert!(clean.contains("style=\"color:red\""), "{clean}");
        assert_eq!(blocked, 1);
    }

    #[test]
    fn style_blocks_are_kept_scoped_and_wrapped() {
        let (clean, blocked) = sanitize_html(
            "<html><head><style>body{background:#eee} .note{color:#003366}\
             p{background:url(https://t.example.net/x)}</style></head>\
             <body><p class=\"note\" id=\"n\">Hi</p></body></html>",
        );
        assert_eq!(blocked, 1);
        assert!(
            clean.starts_with(
                "<style>.nm-mail{background:#eee}.nm-mail .note{color:#003366}</style>\
                 <div class=\"nm-mail\">"
            ),
            "{clean}"
        );
        assert!(clean.contains("<p class=\"note\">Hi</p>"), "{clean}");
        assert!(clean.ends_with("</div>"), "{clean}");
        assert!(!clean.contains("id="), "{clean}");
    }

    /// Card ux-110: background pictures whose address has a query string
    /// with `&`, as social network notifications place post thumbnails.
    #[test]
    fn background_address_with_ampersand_shows_after_show_images() {
        for (html, kept) in [
            (
                "<div style=\"width:130px;;background:url(https://cdn.example.test/p.jpg?a=1&amp;b=2) no-repeat center / cover\">x</div>",
                "style=\"width:130px;background:url(https://cdn.example.test/p.jpg?a=1&amp;b=2) no-repeat center / cover\"",
            ),
            (
                "<div style=\"background-image:url('https://cdn.example.test/p.jpg?a=1&b=2')\">x</div>",
                "style=\"background-image:url('https://cdn.example.test/p.jpg?a=1&amp;b=2')\"",
            ),
            (
                "<div style='background:url(&quot;https://cdn.example.test/p.jpg?a=1&#38;b=2&quot;)'>x</div>",
                "style=\"background:url(&quot;https://cdn.example.test/p.jpg?a=1&amp;b=2&quot;)\"",
            ),
        ] {
            let (clean, blocked, trackers) = sanitize_html_reporting(html, true);
            assert!(clean.contains(kept), "{html}: {clean}");
            assert_eq!(blocked, 0, "{html}");
            assert_eq!(trackers.count, 0, "{html}");
            let (clean, blocked) = sanitize_html_with(html, false);
            assert!(!clean.contains("url("), "{html}: {clean}");
            assert_eq!(blocked, 1, "{html}: {clean}");
        }
        // In a `<style>` block the text is raw: written as it came.
        let html = "<style>td{background:url(https://cdn.example.test/p.jpg?a=1&b=2)}\
                    .t{background-image:url(\"https://cdn.example.test/q.jpg?a&b\")}</style>\
                    <table><tr><td class=\"t\">x</td></tr></table>";
        let (clean, blocked) = sanitize_html_with(html, true);
        assert_eq!(blocked, 0);
        assert!(
            clean.starts_with(
                "<style>.nm-mail td{background:url(https://cdn.example.test/p.jpg?a=1&b=2)}\
                 .nm-mail .t{background-image:url(\"https://cdn.example.test/q.jpg?a&b\")}</style>"
            ),
            "{clean}"
        );
        let (clean, blocked) = sanitize_html_with(html, false);
        assert!(!clean.contains("url("), "{clean}");
        assert_eq!(blocked, 2);
        // A known tracker is removed in every mode, counted as a tracker.
        for allow in [true, false] {
            let (clean, blocked, trackers) = sanitize_html_reporting(
                "<p style=\"background:url(https://u1.ct.sendgrid.net/wf/open?upn=a&amp;b=c)\">x</p>\
                 <style>p{background:url(https://mailtrack.io/s.png?a&b)}</style>",
                allow,
            );
            assert!(!clean.contains("url("), "{clean}");
            assert_eq!(blocked, 0);
            assert_eq!(trackers.count, 2, "{allow}");
        }
    }

    #[test]
    fn entities_in_background_addresses_cannot_break_out() {
        for html in [
            // Decoded in the attribute to `<`: removed.
            "<p style=\"background:url(https://x.example.test/a?&lt;/style&gt;&lt;script&gt;)\">x</p>",
            "<p style=\"background:url(https://x.example.test/a?&#60;/style&#62;)\">x</p>",
            "<p style=\"background:url(https://x.example.test/a?b&#x3c;script)\">x</p>",
            // Raw in a `<style>` block: kept as text, never decoded.
            "<style>p{background:url(https://x.example.test/a?&lt;/style&gt;&lt;script&gt;alert(1)&lt;/script&gt;)}</style><p>x</p>",
            "<style>p{background:url(https://x.example.test/a?&#60;/style&#62;)}</style><p>x</p>",
            "<style>p{background:url(https://x.example.test/a?&amp;lt;/style&amp;gt;)}</style><p>x</p>",
            "<style>p{background:url(https://x.example.test/a?b&</style><script>alert(1)</script>)}</style>",
        ] {
            for allow in [true, false] {
                let (clean, _) = sanitize_html_with(html, allow);
                let lower = clean.to_ascii_lowercase();
                assert!(!lower.contains("<script"), "{html}: {clean}");
                assert_eq!(
                    lower.matches("<style").count(),
                    lower.matches("</style>").count(),
                    "{html}: {clean}"
                );
                if let Some(start) = lower.find("<style>") {
                    let end = lower.find("</style>").unwrap();
                    assert!(!clean[start + 7..end].contains('<'), "{html}: {clean}");
                }
                // Sanitizing the output again changes nothing more.
                let (again, _) = sanitize_html_with(&clean, allow);
                assert!(!again.to_ascii_lowercase().contains("<script"), "{again}");
            }
        }
    }

    #[test]
    fn hostile_style_blocks_cannot_break_out() {
        for html in [
            "<style>p{color:red}</style><script>alert(1)</script>",
            "<style>p{content:\"</style><script>alert(1)</script>\"}</style>",
            "<p title=\"<style>p{color:red}</style>\">x</p>",
            "<style><!-- p{color:red} --></style><img src=x onerror=alert(1)>",
            "<svg><style>p{color:red}</style></svg>",
            "<noscript><style>p{color:red}</style></noscript>",
            "<style>@import 'https://t.example.net/a.css'; p{color:red}</style>",
            "<style>p{color:red}</stylex></style>",
            "<STYLE type=\"text/css\">P{color:red}</STYLE>",
            "<style>/*</style><script>alert(1)</script>*/</style>",
            "<template><style>p{color:red}</style></template>",
        ] {
            let (clean, _) = sanitize_html(html);
            let lower = clean.to_ascii_lowercase();
            assert!(!lower.contains("<script"), "{html}: {clean}");
            assert!(!lower.contains("onerror"), "{html}: {clean}");
            assert!(!lower.contains("@import"), "{html}: {clean}");
            assert_eq!(
                lower.matches("<style").count(),
                lower.matches("</style>").count(),
                "{html}: {clean}"
            );
            if let Some(start) = lower.find("<style>") {
                let end = lower.find("</style>").unwrap();
                let css = &clean[start + 7..end];
                assert!(!css.contains('<'), "{html}: {clean}");
                for rule in css.split('}').filter(|r| !r.is_empty()) {
                    assert!(
                        rule.starts_with(".nm-mail")
                            || rule.starts_with("@media")
                            || rule.starts_with('}'),
                        "{html}: {clean}"
                    );
                }
                assert!(
                    clean[end..].starts_with("</style><div class=\"nm-mail\">"),
                    "{html}: {clean}"
                );
            }
        }
    }

    const PNG: &[u8] =
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

    fn with_picture(html: &str, content_type: &str, cid: &str, data: &[u8]) -> Vec<u8> {
        raw(&format!(
            "Content-Type: multipart/related; boundary=r\r\n\r\n\
             --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\
             --r\r\nContent-Type: {content_type}\r\nContent-ID: <{cid}>\r\n\
             Content-Disposition: inline; filename=\"logo.png\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n\
             --r\r\nContent-Type: application/pdf\r\n\
             Content-Disposition: attachment; filename=\"report.pdf\"\r\n\r\n%PDF-1.4\r\n--r--\r\n",
            base64_encode(data)
        ))
    }

    #[test]
    fn cid_pictures_are_shown_from_their_part() {
        let message = render(&with_picture(
            "<p>Logo:</p><img src=\"cid:logo%40example.test\" alt=\"Logo\">",
            "image/png",
            "logo@example.test",
            PNG,
        ));
        let html = message.html.unwrap();
        let expected = format!("src=\"data:image/png;base64,{}\"", base64_encode(PNG));
        assert!(html.contains(&expected), "{html}");
        assert!(!html.contains("cid:"), "{html}");
        assert_eq!(message.blocked_remote, 0);
        let picture = message
            .attachments
            .iter()
            .find(|a| a.name == "logo.png")
            .unwrap();
        assert!(picture.shown_in_body && picture.inline);
        let report = message
            .attachments
            .iter()
            .find(|a| a.name == "report.pdf")
            .unwrap();
        assert!(!report.shown_in_body);
    }

    #[test]
    fn cid_matching_ignores_case_as_a_fallback() {
        let message = render(&with_picture(
            "<img src=\"CID:Logo@Example.Test\">",
            "image/png",
            "logo@example.test",
            PNG,
        ));
        assert!(message.html.unwrap().contains("data:image/png;base64,"));
    }

    #[test]
    fn cid_parts_are_shown_only_as_real_pictures() {
        // Declared as a picture but holding SVG: never shown.
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>";
        let message = render(&with_picture(
            "<img src=\"cid:x@example.test\">",
            "image/png",
            "x@example.test",
            svg,
        ));
        let html = message.html.unwrap();
        assert!(
            !html.contains("data:image") && !html.contains("cid:"),
            "{html}"
        );
        assert!(message.attachments.iter().all(|a| !a.shown_in_body));
        // The sniffed type wins over the declared one.
        let message = render(&with_picture(
            "<img src=\"cid:x@example.test\">",
            "application/octet-stream",
            "x@example.test",
            PNG,
        ));
        assert!(message.html.unwrap().contains("data:image/png;base64,"));
        // An unknown id is removed and not counted as remote content.
        let message = render(&with_picture(
            "<img src=\"cid:other@example.test\">",
            "image/png",
            "x@example.test",
            PNG,
        ));
        assert!(!message.html.unwrap().contains("<img src"));
        assert_eq!(message.blocked_remote, 0);
    }

    #[test]
    fn oversized_cid_pictures_are_not_shown() {
        let mut big = PNG.to_vec();
        big.resize(MAX_BODY_PICTURE_BYTES + 1, 0);
        let message = render(&with_picture(
            "<img src=\"cid:x@example.test\">",
            "image/png",
            "x@example.test",
            &big,
        ));
        assert!(!message.html.unwrap().contains("data:image"));
        assert!(message.attachments.iter().all(|a| !a.shown_in_body));
    }

    #[test]
    fn the_total_of_cid_pictures_is_capped() {
        let parts: Vec<InlinePart> = (0..5)
            .map(|i| InlinePart {
                content_id: format!("p{i}@example.test"),
                index: i,
                data_url: "data:image/png;base64,AA==".into(),
                size: MAX_BODY_PICTURES_TOTAL / 4,
            })
            .collect();
        let html: String = (0..5)
            .map(|i| format!("<img src=\"cid:p{i}@example.test\">"))
            .collect();
        // Every reference counts: the output holds a copy each time, so a
        // repeated picture uses up the total too (qa review of p4-18).
        let html = format!("{html}<img src=\"cid:p0@example.test\">");
        let clean = sanitize_message(&html, false, parts, None, false);
        assert_eq!(clean.shown_parts, vec![0, 1, 2, 3]);
        assert_eq!(clean.html.matches("data:image/png").count(), 4);
    }

    #[test]
    fn a_picture_repeated_many_times_cannot_inflate_the_document() {
        let size = 1024 * 1024;
        let parts = vec![InlinePart {
            content_id: "x@example.test".into(),
            index: 0,
            data_url: format!("data:image/png;base64,{}", "A".repeat(size / 3 * 4)),
            size,
        }];
        let html = "<img src=\"cid:x@example.test\">".repeat(200);
        let clean = sanitize_message(&html, false, parts, None, false);
        let shown = clean.html.matches("data:image/png").count();
        assert_eq!(shown, MAX_BODY_PICTURES_TOTAL / size);
        assert!(clean.html.len() < MAX_BODY_PICTURES_TOTAL / 3 * 4 + 64 * 1024);
    }

    #[test]
    fn picture_types_are_read_from_the_bytes() {
        assert_eq!(picture_type(PNG), Some("image/png"));
        assert_eq!(picture_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(picture_type(b"GIF89a...."), Some("image/gif"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_type(b"<svg/>"), None);
        assert_eq!(picture_type(b"BM...."), None);
        assert_eq!(picture_type(b""), None);
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(&[0xff, 0xfe]), "//4=");
    }

    #[test]
    fn noscript_is_dropped_with_its_content() {
        let (out, _) = sanitize_html(
            "<p>a</p><noscript><p>words</p><img src=\"https://t.example.test/p.gif\"></noscript><p>b</p>",
        );
        assert_eq!(out, "<p>a</p><p>b</p>");
    }

    #[test]
    fn the_hidden_attribute_is_kept() {
        let (out, _) = sanitize_html("<p hidden>x</p><div hidden=\"until-found\">y</div>");
        assert!(out.contains("<p hidden=\"\">x</p>"), "{out}");
        assert!(out.contains("<div hidden=\"until-found\">y</div>"), "{out}");
    }

    #[test]
    fn a_separated_tag_in_a_pixel_source_does_not_hide_the_pixel() {
        for html in [
            "<img src=\"https://t.example.test/p.gif?a<input>b\" width=\"1\" height=\"1\">",
            "<img src=\"https://t.example.test/p.gif?a<input/>b\" style=\"width:1px;height:1px\">",
        ] {
            let (out, _, trackers) = sanitize_html_reporting(html, true);
            assert!(!out.contains("t.example.test"), "{out}");
            assert_eq!(trackers.count, 1, "{html}");
        }
    }

    #[test]
    fn cite_goes_through_the_link_filter() {
        for bad in [
            "javascript:alert(1)",
            "&Tab;javascript:alert(1)",
            "jav&#x09;ascript:alert(1)",
            "data:text/html,x",
            "vbscript:x",
        ] {
            let (out, _) = sanitize_html(&format!(
                "<blockquote cite=\"{bad}\">x</blockquote><q cite=\"{bad}\">y</q>"
            ));
            assert!(!out.contains("cite="), "{bad}: {out}");
        }
        let (out, _) =
            sanitize_html("<blockquote cite=\"https://www.example.test/a\">x</blockquote>");
        assert!(out.contains("cite=\"https://www.example.test/a\""), "{out}");
    }

    #[test]
    fn removed_elements_keep_the_words_around_them_apart() {
        let (out, _) = sanitize_html(
            "<p>Pick<select><option>One<option>Two</select>or<textarea>Area</textarea>end</p>\
             <marquee>Moving</marquee><blink>Blinking</blink><section>A</section><section>B</section>",
        );
        // Runs of spaces collapse in the frame, as in any HTML.
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        for word in [
            "Pick One",
            "One Two",
            "Two or",
            "or Area",
            "Area end",
            "Moving Blinking",
            "A B",
        ] {
            assert!(out.contains(word), "{word:?} missing: {out}");
        }
        for tag in ["<select", "<option", "<textarea", "<marquee", "<section"] {
            assert!(!out.contains(tag), "{tag} kept: {out}");
        }
        // Inline elements and existing spaces are left alone.
        assert_eq!(
            separate_removed_elements("caf<b>e</b> <select>"),
            "caf<b>e</b> <select>"
        );
        assert_eq!(separate_removed_elements("a<selection>b"), "a<selection>b");
        assert_eq!(separate_removed_elements("a</OPTION>B"), "a</OPTION> B");
        // Punctuation, attribute values, comments and raw text are left
        // alone (qa review).
        for kept in [
            "<p>Press <button>OK</button>.</p>",
            "<a href=\"https://www.example.test/?q=a<form>b\">x</a>",
            "<img alt=\"a<select>b\">",
            "<!-- a<select>b -->",
            "<style>a<select>b{}</style>",
            "<script>a<select>b</script>",
            "<style>\u{202e}<x</style>",
            "<title>\u{e9}<\u{e9}</title>",
            "<textarea>a<select>b</textarea>",
            "x < y <select> z",
        ] {
            assert_eq!(separate_removed_elements(kept), kept);
        }
        // `<!-->` is a whole comment; what follows is text.
        assert_eq!(
            separate_removed_elements("<!-->a<select>b"),
            "<!-->a<select> b"
        );
        assert_eq!(
            separate_removed_elements("<textarea>a</textarea>b"),
            "<textarea>a</textarea> b"
        );
    }

    #[test]
    fn cid_urls_are_percent_decoded() {
        assert_eq!(cid_target("cid:a%40b.test").as_deref(), Some("a@b.test"));
        assert_eq!(cid_target(" CID:x ").as_deref(), Some("x"));
        assert_eq!(cid_target("cid:%zz"), None);
        assert_eq!(cid_target("cid:"), None);
        assert_eq!(cid_target("https://x"), None);
    }
}
