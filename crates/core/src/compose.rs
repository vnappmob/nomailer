//! Composing mail: sanitizing the editor's HTML, deriving its plain-text
//! part, parsing recipient fields, and seeding replies and forwards.
//!
//! See the architecture document, "Mail MVP slice 2". Everything that goes
//! into an outgoing message passes through a sanitizer here, including the
//! quoted original (invariant 7).

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mail_parser::{AddressList, MessageParser};

use crate::backend::mail::EmailAddress;
use crate::backend::submit::OutgoingAttachment;
use crate::message::{MAX_BODY_PICTURE_BYTES, MAX_BODY_PICTURES_TOTAL};
use crate::model::Quote;
use crate::shell::Random;

/// Tags the composer may produce. Everything else is removed, keeping its
/// text.
const COMPOSER_TAGS: &[&str] = &[
    "p",
    "br",
    "strong",
    "b",
    "em",
    "i",
    "u",
    "s",
    "ul",
    "ol",
    "li",
    "a",
    "blockquote",
    "h1",
    "h2",
    "h3",
    "pre",
    "code",
    "hr",
    "img",
    "span",
    "table",
    "colgroup",
    "col",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
];

/// Largest picture, decoded, that the composer's HTML may carry (card
/// p2-sig-01).
pub const MAX_INLINE_IMAGE_BYTES: usize = 256 * 1024;

/// Picture types a `data:` source may have, with the file extension of the
/// inline part.
const IMAGE_TYPES: &[(&str, &str)] = &[
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
];

/// Sanitizes the editor's HTML with the composer's allow-list: links to web
/// and mail addresses, pictures only from `data:` URLs of accepted types and
/// size (nothing is ever fetched, invariant 7), remote pictures of the
/// original of a reply or forward without a `src`, their `https:` address in
/// [`ORIGINAL_SRC`] (card ux-134, D115), text styles on `span`,
/// alignment and indent on blocks, and simple tables (card p4-18). The
/// output is a fragment. Pictures may be up to [`MAX_BODY_PICTURE_BYTES`]
/// each and [`MAX_BODY_PICTURES_TOTAL`] together: the limits of a message
/// body.
#[must_use]
pub fn sanitize_composed(html: &str) -> String {
    sanitize_composed_with(html, MAX_BODY_PICTURE_BYTES, Remote::Marked)
}

/// Like [`sanitize_composed`] with a smaller limit for one picture: a
/// signature's pictures are at most [`MAX_INLINE_IMAGE_BYTES`], and none is
/// remote.
#[must_use]
pub fn sanitize_signature_html(html: &str) -> String {
    sanitize_composed_with(html, MAX_INLINE_IMAGE_BYTES, Remote::None)
}

fn sanitize_composed_with(html: &str, max_picture: usize, remote: Remote) -> String {
    let builder = composer_builder(max_picture, &[], remote);
    finish_images(&builder.clean(html).to_string())
}

/// The attribute that holds the address of a remote picture of the original
/// in a draft's body (card ux-134, D115). Such an `img` has no `src`: a
/// browser starts loading one as soon as an editor creates the element, and
/// a remote `src` from anywhere else (a paste, a template) stays refused.
/// [`inline_images`] turns it into `src` when the message is built.
pub const ORIGINAL_SRC: &str = "data-original-src";

/// Which remote pictures a sanitizer of the composer keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remote {
    /// None: signatures and templates.
    None,
    /// Those marked with [`ORIGINAL_SRC`]: a draft's body.
    Marked,
    /// Those with a remote `src`, which [`finish_images`] then marks: the
    /// original on its way into the editor.
    Original,
}

/// A remote picture address that may be carried: `https:` with a host, and
/// neither a known tracker (D64) nor one with a user name or password.
/// Returned as written, without the white space around it.
fn remote_picture(value: &str) -> Option<&str> {
    let value = value.trim();
    let url = ammonia::url::Url::parse(value).ok()?;
    (is_https(value)
        && url.host_str().is_some_and(|h| !h.is_empty())
        && !crate::trackers::has_user_information(value)
        && !crate::trackers::is_known_tracker(value))
    .then_some(value)
}

fn is_https(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

/// Block elements of received mail that the editor turns into its own
/// paragraphs (card ux-91, D89). Kept, without attributes, only on the way
/// into the editor; `sanitize_composed` removes them again on every save.
const STRUCTURAL_TAGS: &[&str] = &[
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "center",
    "address",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "h4",
    "h5",
    "h6",
    "caption",
    "tfoot",
];

/// Sanitizes the original of a reply or forward, already sanitized by the
/// reading pane's rules ([`crate::message::sanitize_original`]), for the
/// composer's editor (card ux-91, D89): the composer's allow-list with
/// [`STRUCTURAL_TAGS`] added, the content of `style` and `script` elements
/// dropped, pictures from `data:` URLs within the body's limits, and remote
/// pictures with their address in [`ORIGINAL_SRC`] (card ux-134, D115).
#[must_use]
pub fn sanitize_for_editor(html: &str) -> String {
    let mut builder = composer_builder(MAX_BODY_PICTURE_BYTES, STRUCTURAL_TAGS, Remote::Original);
    builder.clean_content_tags(HashSet::from(["style", "script"]));
    finish_images(&builder.clean(html).to_string())
}

/// The composer's allow-list, with `extra` tags allowed without attributes.
fn composer_builder(
    max_picture: usize,
    extra: &[&'static str],
    remote: Remote,
) -> ammonia::Builder<'static> {
    let total = Arc::new(AtomicUsize::new(0));
    let mut builder = ammonia::Builder::empty();
    if remote == Remote::Original {
        // Read for the picture's size and removed by `finish_images`.
        builder.add_tag_attributes("img", ["style"]);
    }
    builder
        .tags(COMPOSER_TAGS.iter().chain(extra).copied().collect())
        .add_tag_attributes("a", ["href"])
        .add_tag_attributes("img", ["src", ORIGINAL_SRC, "alt", "width", "height"])
        .add_tag_attributes("span", ["style"])
        .add_tag_attributes("p", ["style"])
        .add_tag_attributes("h1", ["style"])
        .add_tag_attributes("h2", ["style"])
        .add_tag_attributes("h3", ["style"])
        .add_tag_attributes("li", ["style"])
        .add_tag_attributes(
            "table",
            ["style", "border", "cellpadding", "cellspacing", "align"],
        )
        .add_tag_attributes("col", ["style"])
        .add_tag_attributes("td", ["style", "colspan", "rowspan"])
        .add_tag_attributes("th", ["style", "colspan", "rowspan"])
        .url_schemes(HashSet::from(["http", "https", "mailto", "data"]))
        .url_relative(ammonia::UrlRelative::Deny)
        .link_rel(None)
        .strip_comments(true)
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                ("img", ORIGINAL_SRC) => (remote == Remote::Marked)
                    .then(|| remote_picture(value))
                    .flatten()
                    .map(Into::into),
                ("img", "src") => {
                    if remote == Remote::Original
                        && let Some(address) = remote_picture(value)
                    {
                        return Some(address.into());
                    }
                    let (_, data) = data_image_within(value, max_picture)?;
                    let used = total.fetch_add(data.len(), Ordering::Relaxed) + data.len();
                    (used <= MAX_BODY_PICTURES_TOTAL).then(|| value.into())
                }
                ("img", "width" | "height" | "style") if remote == Remote::Original => {
                    Some(value.into())
                }
                ("img", "width" | "height") => bounded_number(value, 1, 2000).map(Into::into),
                ("table", "border" | "cellpadding" | "cellspacing") => {
                    bounded_number(value, 0, 20).map(Into::into)
                }
                ("td" | "th", "colspan" | "rowspan") => {
                    bounded_number(value, 1, 100).map(Into::into)
                }
                // Table properties' alignment (card ux-97, D96).
                ("table", "align") => {
                    let v = value.trim().to_ascii_lowercase();
                    matches!(v.as_str(), "left" | "center").then(|| v.into())
                }
                (element, "style") => filter_style(element, value).map(Into::into),
                (_, "href") if has_scheme(value, "data") => None,
                _ => Some(value.into()),
            },
        );
    builder
}

/// A whole number within the bounds, written without signs or padding.
fn bounded_number(value: &str, low: u32, high: u32) -> Option<String> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (low..=high).contains(n))
        .map(|n| n.to_string())
}

fn has_scheme(url: &str, scheme: &str) -> bool {
    url.trim_start()
        .get(..scheme.len() + 1)
        .is_some_and(|p| p.eq_ignore_ascii_case(&format!("{scheme}:")))
}

/// Reads a `data:` URL of an accepted picture: its content type and decoded
/// bytes. `None` for any other URL, a type not in the list, bad base64 or a
/// picture over [`MAX_BODY_PICTURE_BYTES`].
#[must_use]
pub fn data_image(url: &str) -> Option<(&'static str, Vec<u8>)> {
    data_image_within(url, MAX_BODY_PICTURE_BYTES)
}

/// Like [`data_image`], with a limit of `max` decoded bytes.
#[must_use]
pub fn data_image_within(url: &str, max: usize) -> Option<(&'static str, Vec<u8>)> {
    let url = url.trim();
    if !has_scheme(url, "data") {
        return None;
    }
    let (meta, payload) = url[5..].split_once(',')?;
    let mut params = meta.split(';').map(str::trim);
    let kind = params.next()?.to_ascii_lowercase();
    let (content_type, _) = IMAGE_TYPES.iter().find(|(t, _)| *t == kind)?;
    if !params.any(|p| p.eq_ignore_ascii_case("base64")) {
        return None;
    }
    // Four characters carry three bytes; refuse before decoding a huge one.
    if payload.len() / 4 * 3 > max + 3 {
        return None;
    }
    let data = base64_decode(payload)?;
    (!data.is_empty() && data.len() <= max).then_some((content_type, data))
}

/// Decodes base64, ignoring whitespace. `None` on any other character or a
/// wrong length.
pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut padding = 0;
    for c in input.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    (padding <= 2 && bits < 6).then_some(out)
}

/// Keeps only `color` and `font-size` with plain values from a `style`
/// attribute; `None` when nothing is left.
fn filter_style(element: &str, style: &str) -> Option<String> {
    let mut kept = Vec::new();
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        let lower = value.to_ascii_lowercase();
        let ok = match (element, name.as_str()) {
            ("span", "color" | "background-color") => is_plain_colour(&lower),
            ("span", "font-size") => is_plain_size(&lower),
            ("span", "font-family") => is_font_list(value),
            ("p" | "h1" | "h2" | "h3" | "li", "text-align") => {
                matches!(lower.as_str(), "left" | "center" | "right" | "justify")
            }
            ("p" | "h1" | "h2" | "h3" | "li", "margin-left") => is_pixels(&lower, 0, 400),
            ("table", "border-collapse") => lower == "collapse",
            ("table" | "col" | "td" | "th", "width" | "min-width") => is_pixels(&lower, 1, 2000),
            // What tables carry since card ux-97 (D96): borders in one colour,
            // a centred table, cell shading and vertical alignment.
            ("table" | "td" | "th", "border") => is_plain_border(&lower),
            ("table", "margin-left" | "margin-right") => lower == "auto",
            ("td" | "th", "background-color") => is_plain_colour(&lower),
            ("td" | "th", "vertical-align") => {
                matches!(lower.as_str(), "top" | "middle" | "bottom")
            }
            _ => false,
        };
        if ok && !kept.iter().any(|(n, _): &(String, String)| *n == name) {
            // Font names keep their case; everything else is lower case.
            let value = if name == "font-family" {
                value.to_owned()
            } else {
                lower
            };
            kept.push((name, value));
        }
    }
    (!kept.is_empty()).then(|| {
        kept.iter()
            .map(|(n, v)| format!("{n}: {v}"))
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// A list of font names: letters, digits, spaces, hyphens, quotes and
/// commas, at most 200 characters, quotes balanced.
fn is_font_list(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " -,'\"".contains(c))
        && value.matches('"').count().is_multiple_of(2)
        && value.matches('\'').count().is_multiple_of(2)
}

/// `none`, or a solid border of one to three pixels in a plain colour, such as
/// `1px solid #a5a5a5` (card ux-97).
fn is_plain_border(value: &str) -> bool {
    if value == "none" {
        return true;
    }
    let parts: Vec<&str> = value.splitn(3, ' ').collect();
    matches!(parts.as_slice(), [width, "solid", colour] if is_pixels(width, 1, 3) && is_plain_colour(colour.trim()))
}

/// A whole number of pixels within the bounds, such as `40px`.
fn is_pixels(value: &str, low: u32, high: u32) -> bool {
    value
        .strip_suffix("px")
        .and_then(|n| bounded_number(n, low, high))
        .is_some_and(|n| value.len() == n.len() + 2)
}

/// `#rgb`, `#rrggbb` or `rgb(r, g, b)` with numbers up to 255.
fn is_plain_colour(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    value
        .strip_prefix("rgb(")
        .and_then(|v| v.strip_suffix(')'))
        .is_some_and(|inner| {
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            parts.len() == 3 && parts.iter().all(|p| p.parse::<u8>().is_ok())
        })
}

/// A number from 6 to 72 followed by `px` or `pt`.
fn is_plain_size(value: &str) -> bool {
    let Some(number) = value
        .strip_suffix("px")
        .or_else(|| value.strip_suffix("pt"))
    else {
        return false;
    };
    let digits_ok = !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit() || c == '.')
        && number.matches('.').count() <= 1;
    digits_ok
        && number
            .parse::<f32>()
            .is_ok_and(|n| (6.0..=72.0).contains(&n))
}

/// Removes `img` elements whose source the sanitizer dropped, so a refused
/// picture leaves nothing behind, and moves a remote `src` (which only the
/// original on its way into the editor can still have) to [`ORIGINAL_SRC`].
/// Such an original's picture gets the size it is shown in as attributes.
/// The input is the sanitizer's output, in which `<` in text is escaped and
/// attribute values are double-quoted.
fn finish_images(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = serialized_tag_end(after) else {
            out.push_str(&rest[at..]);
            return out;
        };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let tag = if tag_name(tag) == "img" {
            let tag = match (image_source(tag), value_of(tag, ORIGINAL_SRC)) {
                (Some((start, len)), _) if is_https(&tag[start..start + len]) => {
                    let name = start - "src=\"".len();
                    format!("{}{ORIGINAL_SRC}{}", &tag[..name], &tag[name + 3..])
                }
                // One source only: the picture the message itself carries.
                (Some(_), Some((start, len))) => {
                    let name = start - ORIGINAL_SRC.len() - " =\"".len();
                    format!("{}{}", &tag[..name], &tag[start + len + 1..])
                }
                (None, None) => continue,
                _ => tag.to_owned(),
            };
            with_plain_size(tag)
        } else {
            tag.to_owned()
        };
        out.push('<');
        out.push_str(&tag);
        out.push('>');
    }
    out.push_str(rest);
    out
}

/// An `img` tag with the size of [`picture_size`] in its `width` and
/// `height`, and without `style`; unchanged when it already is that.
fn with_plain_size(mut tag: String) -> String {
    let (width, height) = picture_size(&tag);
    let sizes = [("width", width), ("height", height)].map(|(n, v)| (n, v.map(|v| v.to_string())));
    let plain = value_of(&tag, "style").is_none()
        && sizes.iter().all(|(name, value)| {
            value_of(&tag, name).map(|(start, len)| &tag[start..start + len]) == value.as_deref()
        });
    if plain {
        return tag;
    }
    for name in ["style", "width", "height"] {
        if let Some((start, len)) = value_of(&tag, name) {
            tag.replace_range(start - name.len() - " =\"".len()..=start + len, "");
        }
    }
    for (name, value) in sizes {
        if let Some(value) = value {
            tag.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    tag
}

/// The size in pixels a sanitized `img` tag declares: its `style` before its
/// attributes, limited by a `max-width` in pixels with the height scaled
/// along. A percentage in `style` leaves the attribute's size.
fn picture_size(tag: &str) -> (Option<u32>, Option<u32>) {
    let value = |name: &str| {
        value_of(tag, name).map_or_else(String::new, |(start, len)| {
            decode_entities(&tag[start..start + len])
        })
    };
    let style = value("style").to_ascii_lowercase();
    let declared = |name: &str| {
        let found = style
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .rfind(|(n, _)| n.trim() == name)?;
        Some(found.1.trim().trim_end_matches("!important").trim())
    };
    let size = |name: &str| match declared(name) {
        Some("auto") => None,
        own => own.and_then(pixels).or_else(|| pixels(&value(name))),
    };
    let (width, height) = (size("width"), size("height"));
    match (width, declared("max-width").and_then(pixels)) {
        (Some(w), Some(max)) if w > max => {
            let scaled = height.map(|h| ((h * max + w / 2) / w).max(1));
            (Some(max), scaled)
        }
        _ => (width, height),
    }
}

/// A length of 1 to 2000 pixels, with or without `px`, rounded.
fn pixels(value: &str) -> Option<u32> {
    let value = value.trim().to_ascii_lowercase();
    let number = value.strip_suffix("px").unwrap_or(&value).trim_end();
    if !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let rounded = number.parse::<f64>().ok()?.round();
    (1.0..=2000.0)
        .contains(&rounded)
        .then(|| format!("{rounded}").parse().ok())
        .flatten()
}

/// A quote for a frame that may load nothing (card ux-134, D115): each
/// remote picture's address is replaced by a drawn "image blocked" box, a
/// `data:` picture of the size the `img` declares. The element keeps its
/// other attributes, so the original's layout and hidden pictures stay as
/// they are. The input is the reading pane's sanitizer output.
#[must_use]
pub fn block_remote_pictures(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..=at]);
        rest = &rest[at + 1..];
        let end = serialized_tag_end(rest).unwrap_or(rest.len());
        let tag = &rest[..end];
        match image_source(tag) {
            Some((start, len)) if tag_name(tag) == "img" && is_https(&tag[start..start + len]) => {
                out.push_str(&tag[..start]);
                out.push_str(&blocked_box(tag));
                out.push_str(&tag[start + len..]);
            }
            _ => out.push_str(tag),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The box drawn for a blocked picture (design system, "The original in the
/// body"), without its text when it does not fit.
fn blocked_box(tag: &str) -> String {
    let (width, height) = match picture_size(tag) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w.min(70)),
        (None, h) => (132, h.unwrap_or(34)),
    };
    let text = if width >= 80 && height >= 16 {
        "%3Ctext x='50%25' y='50%25' dy='.35em' text-anchor='middle' font-family='sans-serif' \
         font-size='11' fill='%23566663'%3Eimage blocked%3C/text%3E"
    } else {
        ""
    };
    format!(
        "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='{width}' \
         height='{height}'%3E%3Crect width='100%25' height='100%25' rx='4' \
         fill='%23dfe6ec'/%3E{text}%3C/svg%3E"
    )
}

/// A sanitized fragment without its pictures: the version of a signature
/// that a server keeps (card p2-sig-01).
#[must_use]
pub fn without_pictures(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<img") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        rest = after.get(tag_end(after) + 1..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// Replaces every `data:` picture in a sanitized body with a `cid:`
/// reference and returns the pictures as inline parts. The Content-IDs are
/// derived from `message_id`, so every attempt builds the same message; one
/// picture used twice becomes one part. A remote picture of the original
/// gets its address back as `src` (card ux-134, D115); any other source is
/// emptied.
#[must_use]
pub fn inline_images(html: &str, message_id: &str) -> (String, Vec<OutgoingAttachment>) {
    let mut out = String::with_capacity(html.len());
    let mut parts: Vec<(String, OutgoingAttachment)> = Vec::new();
    // Tag by tag, so that `<img` inside an attribute value or a style sheet
    // is not taken for a picture (the reading pane's output, in a quote,
    // has both; card ux-91 security review).
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = serialized_tag_end(after) else {
            out.push_str(&rest[at..]);
            rest = "";
            break;
        };
        let tag = &after[..end];
        rest = &after[end + 1..];
        out.push('<');
        match tag_name(tag).as_str() {
            "img" => match image_source(tag) {
                // A picture of a quote, which keeps the original's address.
                Some((start, len)) if is_https(&tag[start..start + len]) => out.push_str(tag),
                Some((start, len)) => {
                    let src = &tag[start..start + len];
                    let content_id = if let Some((_, part)) = parts.iter().find(|(s, _)| s == src) {
                        part.content_id.clone().unwrap_or_default()
                    } else if let Some((content_type, data)) = data_image(src) {
                        let n = parts.len() + 1;
                        let ext = IMAGE_TYPES
                            .iter()
                            .find(|(t, _)| *t == content_type)
                            .map_or("bin", |(_, e)| e);
                        let content_id = format!("image{n}.{message_id}");
                        parts.push((
                            src.to_owned(),
                            OutgoingAttachment {
                                name: format!("image{n}.{ext}"),
                                content_type: content_type.to_owned(),
                                data,
                                content_id: Some(content_id.clone()),
                            },
                        ));
                        content_id
                    } else {
                        String::new()
                    };
                    out.push_str(&tag[..start]);
                    if !content_id.is_empty() {
                        out.push_str("cid:");
                        out.push_str(&escape_html(&content_id));
                    }
                    out.push_str(&tag[start + len..]);
                }
                None => match value_of(tag, ORIGINAL_SRC) {
                    Some((start, _)) => {
                        let name = start - ORIGINAL_SRC.len() - "=\"".len();
                        out.push_str(&tag[..name]);
                        out.push_str("src");
                        out.push_str(&tag[name + ORIGINAL_SRC.len()..]);
                    }
                    None => out.push_str(tag),
                },
            },
            "style" => {
                // A style sheet's text is copied as it is, up to its end tag.
                out.push_str(tag);
                out.push('>');
                let close = rest.find("</style").unwrap_or(rest.len());
                out.push_str(&rest[..close]);
                rest = &rest[close..];
                continue;
            }
            _ => out.push_str(tag),
        }
        out.push('>');
    }
    out.push_str(rest);
    (out, parts.into_iter().map(|(_, p)| p).collect())
}

/// Index of the `>` that closes a tag of serialized, sanitized HTML, in
/// which every attribute value is double-quoted (a `'` in a value is just a
/// character); `None` when the tag never closes.
fn serialized_tag_end(tag: &str) -> Option<usize> {
    let mut quoted = false;
    for (i, c) in tag.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '>' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

/// The lower-case name of a tag's text (`/p` gives `/p`).
fn tag_name(tag: &str) -> String {
    tag.split(|c: char| c.is_ascii_whitespace() || c == '>')
        .next()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Where the double-quoted `src` value sits in a sanitized `img` tag.
fn image_source(tag: &str) -> Option<(usize, usize)> {
    value_of(tag, "src")
}

/// Where the double-quoted value of an attribute sits in a sanitized tag. A
/// value holds no `"`, so the name with its opening quote is never found
/// inside one.
fn value_of(tag: &str, name: &str) -> Option<(usize, usize)> {
    let opening = format!(" {name}=\"");
    let at = tag.find(&opening)? + opening.len();
    let len = tag[at..].find('"')?;
    Some((at, len))
}

/// The plain-text form of a horizontal rule: the line Outlook writes above
/// the original of a reply or forward.
const SEPARATOR_TEXT: &str = "________________________________";

/// Wraps a sanitized body in a complete document for the `text/html` part.
#[must_use]
pub fn outgoing_html(body: &str, quote: Option<&Quote>) -> String {
    let mut html = String::from("<!doctype html><html><head><meta charset=\"utf-8\"></head><body>");
    html.push_str(body);
    if let Some(quote) = quote {
        html.push_str("<br>");
        html.push_str(&quote.html);
    }
    html.push_str("</body></html>");
    html
}

/// The `text/plain` part for a body and an optional quote.
#[must_use]
pub fn outgoing_text(body_html: &str, quote: Option<&Quote>) -> String {
    let mut text = html_to_text(body_html);
    if let Some(quote) = quote {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&quote.text);
    }
    text
}

/// The `text/plain` body of a draft written in plain text (card ux-97,
/// D96): the composer keeps one paragraph per line, so each paragraph is a
/// line, `<br>` a line break and an empty paragraph an empty line. Spaces
/// are kept as typed. A quote follows after an empty line.
#[must_use]
pub fn plain_draft_text(body_html: &str, quote: Option<&Quote>) -> String {
    let mut out = String::new();
    let mut rest = body_html;
    let mut in_line = false;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<') {
            let end = tag_end(after);
            let tag = &after[..end];
            let closing = tag.starts_with('/');
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase();
            match (name.as_str(), closing) {
                ("br", _) => out.push('\n'),
                ("p" | "div" | "li" | "h1" | "h2" | "h3" | "pre" | "blockquote", false) => {
                    in_line = true;
                }
                ("p" | "div" | "li" | "h1" | "h2" | "h3" | "pre", true) if in_line => {
                    out.push('\n');
                    in_line = false;
                }
                _ => {}
            }
            rest = after.get(end + 1..).unwrap_or_default();
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            out.push_str(&decode_entities(&rest[..end]).replace('\u{a0}', " "));
            rest = &rest[end..];
        }
    }
    let mut text = out.trim_end_matches('\n').to_owned();
    if let Some(quote) = quote {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&quote.text);
    }
    text
}

// ---- plain text from sanitized HTML ----------------------------------------

/// Converts HTML that went through [`sanitize_composed`] into plain text:
/// paragraphs separated by blank lines, list items with `-` or numbers,
/// block quotes with `>`, links followed by their address.
///
/// The input must be the sanitizer's output: well-formed, with `<` in text
/// escaped. Other input gives readable but unspecified text.
#[must_use]
pub fn html_to_text(html: &str) -> String {
    let mut w = TextWriter::default();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<') {
            let end = tag_end(after);
            w.tag(&after[..end]);
            rest = after.get(end + 1..).unwrap_or_default();
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            w.text(&decode_entities(&rest[..end]));
            rest = &rest[end..];
        }
    }
    w.finish()
}

/// Index of the `>` that closes a tag, skipping quoted attribute values.
fn tag_end(tag: &str) -> usize {
    let mut quote: Option<char> = None;
    for (i, c) in tag.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return i,
            _ => {}
        }
    }
    tag.len()
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';').filter(|&j| j <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..semi];
        let decoded = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The value of attribute `name` in a start tag's text.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let after = &rest[i + name.len()..];
        let before_ok = rest[..i].ends_with(char::is_whitespace);
        if before_ok && let Some(value) = after.trim_start().strip_prefix('=') {
            let value = value.trim_start();
            let (quote, body) = match value.chars().next() {
                Some(q @ ('"' | '\'')) => (Some(q), &value[1..]),
                _ => (None, value),
            };
            let end = match quote {
                Some(q) => body.find(q).unwrap_or(body.len()),
                None => body.find(char::is_whitespace).unwrap_or(body.len()),
            };
            return Some(decode_entities(&body[..end]));
        }
        rest = after;
    }
    None
}

#[derive(Default)]
struct TextWriter {
    out: String,
    /// Line breaks owed before the next text: 1 newline, 2 blank line.
    pending: u8,
    /// Quote depth of the blank line owed, the shallowest seen since the
    /// break was requested.
    blank_depth: usize,
    line_started: bool,
    quote_depth: usize,
    /// One entry per open list: the next number, or `None` for bullets.
    lists: Vec<Option<u32>>,
    marker: Option<String>,
    pre: usize,
    /// Open links: the address and where their text starts in `out`.
    links: Vec<(Option<String>, usize)>,
    /// Cells started in the current table row.
    cells: usize,
    /// Open table cells; paragraphs inside a cell do not break the line.
    cell_depth: usize,
}

impl TextWriter {
    fn brk(&mut self, n: u8) {
        self.blank_depth = if self.pending == 0 {
            self.quote_depth
        } else {
            self.blank_depth.min(self.quote_depth)
        };
        self.pending = self.pending.max(n);
    }

    fn quote_prefix(&self) -> String {
        "> ".repeat(self.quote_depth)
    }

    fn start_line(&mut self) {
        if self.line_started {
            return;
        }
        if !self.out.is_empty() {
            let prefix = "> ".repeat(self.blank_depth.min(self.quote_depth));
            for _ in 1..self.pending.max(1) {
                self.out.push('\n');
                self.out.push_str(prefix.trim_end());
            }
            self.out.push('\n');
        }
        self.pending = 0;
        self.out.push_str(&self.quote_prefix());
        self.out
            .push_str(&"   ".repeat(self.lists.len().saturating_sub(1)));
        if let Some(marker) = self.marker.take() {
            self.out.push_str(&marker);
        }
        self.line_started = true;
    }

    fn text(&mut self, s: &str) {
        if self.pre > 0 {
            for (i, line) in s.split('\n').enumerate() {
                if i > 0 {
                    self.line_started = false;
                    self.pending = 1;
                }
                if !line.is_empty() {
                    if self.pending > 0 {
                        self.line_started = false;
                    }
                    self.start_line();
                    self.out.push_str(line);
                }
            }
            return;
        }
        let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let leading = s.starts_with(char::is_whitespace);
        let trailing = s.ends_with(char::is_whitespace);
        if collapsed.is_empty() {
            if leading && self.line_started && self.pending == 0 && !self.out.ends_with(' ') {
                self.out.push(' ');
            }
            return;
        }
        if self.pending > 0 {
            self.line_started = false;
        }
        if self.line_started && leading && !self.out.ends_with([' ', '\t']) {
            self.out.push(' ');
        }
        self.start_line();
        self.out.push_str(&collapsed);
        if trailing {
            self.out.push(' ');
        }
    }

    fn tag(&mut self, tag: &str) {
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        let in_list = !self.lists.is_empty();
        match (name.as_str(), closing) {
            ("br", _) => {
                self.pending = (self.pending + 1).min(2);
                self.line_started = false;
                if self.pending == 1 && self.out.ends_with(' ') {
                    self.out.pop();
                }
            }
            ("p" | "div" | "h1" | "h2" | "h3", true) if self.cell_depth > 0 => self.text(" "),
            ("p" | "div" | "h1" | "h2" | "h3", false) if self.cell_depth > 0 => {}
            ("p" | "div" | "h1" | "h2" | "h3", _) => self.brk(if in_list { 1 } else { 2 }),
            ("pre", false) => {
                self.brk(2);
                self.pre += 1;
            }
            ("pre", true) => {
                self.pre = self.pre.saturating_sub(1);
                self.brk(2);
            }
            ("blockquote", false) => {
                self.brk(2);
                self.quote_depth += 1;
            }
            ("blockquote", true) => {
                self.brk(2);
                self.quote_depth = self.quote_depth.saturating_sub(1);
                self.blank_depth = self.blank_depth.min(self.quote_depth);
            }
            ("ul" | "ol", false) => {
                self.brk(if in_list { 1 } else { 2 });
                self.lists.push((name == "ol").then_some(1));
            }
            ("ul" | "ol", true) => {
                self.lists.pop();
                self.brk(if self.lists.is_empty() { 2 } else { 1 });
            }
            ("li", false) => {
                self.brk(1);
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let marker = format!("{n}. ");
                        *n += 1;
                        marker
                    }
                    _ => "- ".into(),
                });
            }
            ("li", true) => self.brk(1),
            ("table", _) => {
                self.brk(2);
                self.cell_depth = 0;
            }
            ("tr", _) => {
                self.brk(1);
                self.cells = 0;
                self.cell_depth = 0;
            }
            ("td" | "th", false) => {
                if self.cells > 0 && self.line_started && self.pending == 0 {
                    let trimmed = self.out.trim_end_matches(' ').len();
                    self.out.truncate(trimmed);
                    self.out.push('\t');
                }
                self.cells += 1;
                self.cell_depth += 1;
            }
            ("td" | "th", true) => self.cell_depth = self.cell_depth.saturating_sub(1),
            ("hr", _) => {
                self.brk(2);
                self.text(SEPARATOR_TEXT);
                self.brk(2);
            }
            ("img", _) => {
                // A remote picture of the original is not mentioned (D115).
                if value_of(tag, ORIGINAL_SRC).is_none()
                    && let Some(alt) = attribute(tag, "alt").filter(|a| !a.trim().is_empty())
                {
                    self.text(&alt);
                }
            }
            ("a", false) => {
                let href = attribute(tag, "href");
                self.links.push((href, self.out.len()));
            }
            ("a", true) => {
                if let Some((Some(href), start)) = self.links.pop() {
                    let label = self.out.get(start..).unwrap_or_default().trim().to_owned();
                    let target = href.strip_prefix("mailto:").unwrap_or(&href);
                    if !label.is_empty() && label != target && label != href {
                        let _ = write!(self.out, " <{target}>");
                    }
                }
            }
            _ => {}
        }
        if self.pending > 0 && !matches!(name.as_str(), "a") {
            let trimmed = self.out.trim_end_matches(' ').len();
            self.out.truncate(trimmed);
        }
    }

    fn finish(self) -> String {
        let lines: Vec<&str> = self.out.lines().map(str::trim_end).collect();
        lines.join("\n").trim().to_owned()
    }
}

// ---- recipients --------------------------------------------------------------

/// Why a recipient field could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressError {
    /// The entry as the user typed it.
    pub entry: String,
}

/// Parses a recipient field: addresses separated by commas or semicolons,
/// each either `name@example.com` or `Name <name@example.com>`.
///
/// # Errors
///
/// Returns the first entry that is not a plausible address.
pub fn parse_addresses(field: &str) -> Result<Vec<EmailAddress>, AddressError> {
    let mut out = Vec::new();
    let mut entry = String::new();
    let mut quoted = false;
    let mut angle = false;
    for c in field.chars().chain([',']) {
        match c {
            '"' => {
                quoted = !quoted;
                entry.push(c);
            }
            '<' if !quoted => {
                angle = true;
                entry.push(c);
            }
            '>' if !quoted => {
                angle = false;
                entry.push(c);
            }
            ',' | ';' if !quoted && !angle => {
                let trimmed = entry.trim();
                if !trimmed.is_empty() {
                    out.push(parse_one(trimmed).ok_or_else(|| AddressError {
                        entry: trimmed.to_owned(),
                    })?);
                }
                entry.clear();
            }
            _ => entry.push(c),
        }
    }
    Ok(out)
}

fn parse_one(entry: &str) -> Option<EmailAddress> {
    let (name, email) = match entry.rfind('<') {
        Some(open) => {
            let email = entry[open + 1..].strip_suffix('>')?.trim();
            let name = entry[..open].trim().trim_matches('"').trim();
            ((!name.is_empty()).then(|| name.to_owned()), email)
        }
        None => (None, entry),
    };
    valid_email(email).then(|| EmailAddress {
        name,
        email: email.to_owned(),
    })
}

/// A deliberately loose check: one `@` with something on each side, no
/// whitespace, no control or delimiter characters. The server decides the
/// rest.
#[must_use]
pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>,;:\"()[]\\".contains(c))
}

/// Formats addresses for a recipient field, the inverse of
/// [`parse_addresses`].
#[must_use]
pub fn format_addresses(list: &[EmailAddress]) -> String {
    list.iter()
        .map(|a| match &a.name {
            Some(name) if !name.trim().is_empty() => {
                if name.contains([',', ';', '<', '>', '"']) {
                    format!("\"{}\" <{}>", name.replace('"', ""), a.email)
                } else {
                    format!("{name} <{}>", a.email)
                }
            }
            _ => a.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---- Message-ID ----------------------------------------------------------------

/// A new `Message-ID` (without angle brackets): 128 random bits in hex, at
/// the sender's domain.
#[must_use]
pub fn new_message_id<R: Random>(random: &R, sender: &str) -> String {
    let mut bytes = [0u8; 16];
    random.fill_bytes(&mut bytes);
    let mut id = String::with_capacity(48);
    for b in bytes {
        let _ = write!(id, "{b:02x}");
    }
    let domain = sender
        .rsplit_once('@')
        .map(|(_, d)| d)
        .filter(|d| !d.is_empty() && valid_email(&format!("x@{d}")))
        .unwrap_or("nomailer.invalid");
    format!("{id}@{domain}")
}

// ---- reply and forward -------------------------------------------------------

/// How a new draft relates to an existing message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyMode {
    Reply,
    ReplyAll,
    Forward,
    /// A forward with the original attached as `message/rfc822` and not
    /// quoted (card p4-22).
    ForwardAttachment,
}

/// The fields of a reply or forward taken from the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplySeed {
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub subject: String,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// The original, for the body of the new draft (card ux-91, D89).
    pub original: QuotedOriginal,
}

/// The original of a reply or forward as the new draft starts with it
/// (card ux-91, D89): Outlook's header block and the original body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotedOriginal {
    /// A horizontal rule and the From / Sent / To / Cc / Subject paragraph,
    /// every value escaped; passes [`sanitize_composed`] unchanged.
    pub header_html: String,
    /// The original body: HTML sanitized by the reading pane's rules without
    /// trackers, its remote pictures with their `https:` address (D115) and
    /// its `cid:` pictures as `data:` URLs, or plain
    /// text as escaped paragraphs.
    pub body_html: String,
    /// The original's plain text.
    pub body_text: String,
    /// The editor cannot hold the body without losing its layout
    /// ([`is_complex_original`]).
    pub complex: bool,
}

impl QuotedOriginal {
    /// The new draft's body and quote. A simple original is all in the
    /// body, made ready for the editor, and there is no quote; a complex
    /// one leaves its body as the quote, shown in a read-only frame and
    /// appended when sending.
    #[must_use]
    pub fn draft_parts(&self) -> (String, Option<Quote>) {
        if self.complex {
            (
                self.header_html.clone(),
                Some(Quote {
                    html: self.body_html.clone(),
                    text: self.body_text.clone(),
                }),
            )
        } else {
            (
                format!(
                    "{}{}",
                    self.header_html,
                    sanitize_for_editor(&self.body_html)
                ),
                None,
            )
        }
    }
}

fn addresses(list: Option<&AddressList<'_>>) -> Vec<EmailAddress> {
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

/// Adds `prefix` (`Re` or `Fwd`) unless the subject already has it or one of
/// `also`.
fn prefixed(subject: &str, prefix: &str, also: &[&str]) -> String {
    let trimmed = subject.trim();
    let lower = trimmed.to_ascii_lowercase();
    let has = std::iter::once(prefix)
        .chain(also.iter().copied())
        .any(|p| lower.starts_with(&format!("{}:", p.to_ascii_lowercase())));
    if has {
        trimmed.to_owned()
    } else {
        format!("{prefix}: {trimmed}")
    }
}

/// Escapes text for HTML element content and attribute values.
#[must_use]
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Plain text as escaped paragraphs: one at each blank line, `<br>` at
/// each line end.
pub(crate) fn text_to_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::new();
    for paragraph in text.trim_end().split("\n\n") {
        let paragraph = paragraph.trim_matches('\n');
        if paragraph.trim().is_empty() {
            continue;
        }
        out.push_str("<p>");
        out.push_str(&escape_html(paragraph).replace('\n', "<br>"));
        out.push_str("</p>");
    }
    out
}

/// Addresses as Outlook's header block writes them: "Name <address>",
/// separated by "; ".
fn header_addresses(list: &[EmailAddress]) -> String {
    list.iter()
        .map(|a| match &a.name {
            Some(name) if !name.trim().is_empty() => format!("{} <{}>", name.trim(), a.email),
            _ => a.email.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "Wednesday, 25 November 2026 09:12", in the time zone the date was
/// written in; `None` for a date that is not a real day.
fn sent_line(date: &mail_parser::DateTime) -> Option<String> {
    let month = MONTHS.get(usize::from(date.month).checked_sub(1)?)?;
    let leap = date.year.is_multiple_of(4)
        && (!date.year.is_multiple_of(100) || date.year.is_multiple_of(400));
    let days_in_month = match date.month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=days_in_month).contains(&date.day) || date.hour > 23 || date.minute > 59 {
        return None;
    }
    // Days since 1970-01-01, which was a Thursday (H. Hinnant's algorithm).
    let y = i64::from(date.year) - i64::from(date.month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(date.month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(date.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let weekday = WEEKDAYS[usize::try_from((days + 3).rem_euclid(7)).ok()?];
    Some(format!(
        "{weekday}, {} {month} {} {:02}:{:02}",
        date.day, date.year, date.hour, date.minute
    ))
}

/// Outlook's header block above the original (card ux-91, D89).
fn header_block(
    from: &[EmailAddress],
    date: Option<&mail_parser::DateTime>,
    to: &[EmailAddress],
    cc: &[EmailAddress],
    subject: &str,
) -> String {
    let mut lines = vec![("From", header_addresses(from))];
    if let Some(sent) = date.and_then(sent_line) {
        lines.push(("Sent", sent));
    }
    if !to.is_empty() {
        lines.push(("To", header_addresses(to)));
    }
    if !cc.is_empty() {
        lines.push(("Cc", header_addresses(cc)));
    }
    lines.push(("Subject", subject.replace(['\r', '\n'], " ")));
    let body = lines
        .iter()
        .map(|(label, value)| format!("<strong>{label}:</strong> {}", escape_html(value)))
        .collect::<Vec<_>>()
        .join("<br>");
    format!("<hr><p>{body}</p>")
}

/// Whether the editor cannot hold a sanitized HTML original without losing
/// its layout (card ux-91, D89): a table in a table, a centred table, more
/// than four tables, a background colour or picture, floating or
/// positioned boxes, flex or grid layout, or `@media` rules. A heuristic;
/// ordinary mail from mail clients is simple. Content the sender hid with
/// `hidden` also makes it complex (card ux-105): the editor does not keep
/// the attribute, so the read-only frame keeps that content hidden.
///
/// The input must be the reading pane's sanitizer output, in which `<` in
/// text is escaped.
#[must_use]
pub fn is_complex_original(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut depth = 0_usize;
    let mut tables = 0_usize;
    let mut rest = lower.as_str();
    while let Some(at) = rest.find('<') {
        let after = &rest[at + 1..];
        let end = serialized_tag_end(after).unwrap_or(after.len());
        let tag = &after[..end];
        rest = after.get(end + 1..).unwrap_or_default();
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        if !closing && attribute(tag, "hidden").is_some() {
            return true;
        }
        match (name, closing) {
            ("table", true) => depth = depth.saturating_sub(1),
            ("style", false) => {
                let close = rest.find("</style").unwrap_or(rest.len());
                if rest[..close].contains("@media") {
                    return true;
                }
                rest = &rest[close..];
                continue;
            }
            ("table", false) => {
                tables += 1;
                if depth > 0
                    || tables > 4
                    || attribute(tag, "align").is_some_and(|a| a.trim() == "center")
                {
                    return true;
                }
                depth += 1;
            }
            _ => {}
        }
        if closing {
            continue;
        }
        if attribute(tag, "bgcolor").is_some_and(|c| !is_blank_colour(&c))
            || attribute(tag, "background").is_some()
            || attribute(tag, "style").is_some_and(|s| is_layout_style(&s))
        {
            return true;
        }
    }
    false
}

/// White or no colour at all.
fn is_blank_colour(value: &str) -> bool {
    let v: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    matches!(
        v.to_ascii_lowercase().as_str(),
        "" | "white"
            | "#fff"
            | "#ffffff"
            | "transparent"
            | "none"
            | "inherit"
            | "initial"
            | "rgb(255,255,255)"
    )
}

/// A `style` attribute that lays a box out in a way the editor cannot keep.
fn is_layout_style(style: &str) -> bool {
    style.split(';').any(|declaration| {
        let Some((name, value)) = declaration.split_once(':') else {
            return false;
        };
        let name = name.trim();
        let value = value.trim().trim_end_matches("!important").trim();
        match name {
            "background-image" => !is_blank_colour(value),
            "background" | "background-color" => value.contains("url(") || !is_blank_colour(value),
            "float" => value != "none",
            "position" => matches!(value, "absolute" | "fixed" | "sticky"),
            "display" => matches!(
                value,
                "flex" | "inline-flex" | "grid" | "inline-grid" | "inline-block"
            ),
            _ => false,
        }
    })
}

/// Builds the recipients, subject, threading headers and quote of a reply or
/// forward from the original raw message. `own` lists the user's own
/// addresses, which reply all leaves out. Returns `None` if the original
/// cannot be parsed.
#[must_use]
pub fn reply_seed(raw: &[u8], mode: ReplyMode, own: &[String]) -> Option<ReplySeed> {
    let message = MessageParser::default().parse(raw)?;
    let from = addresses(message.from().as_ref());
    let reply_to = addresses(message.reply_to().as_ref());
    let to = addresses(message.to().as_ref());
    let cc = addresses(message.cc().as_ref());
    let subject = message.subject().unwrap_or_default();

    let mut references: Vec<String> = message
        .references()
        .map(|list| list.iter().map(str::to_owned).collect())
        .unwrap_or_default();
    if references.is_empty() {
        references = message
            .in_reply_to()
            .map(|list| list.iter().map(str::to_owned).collect())
            .unwrap_or_default();
    }
    // The last reference names the message this one carries (D116), whatever
    // the original's own headers list. An original without a usable id gets
    // no reference at all: its own would name somebody else's message.
    let message_id = usable_message_id(&message);
    references.retain(|id| crate::mime::is_plain_id(id) && message_id.as_ref() != Some(id));
    match &message_id {
        Some(id) => references.push(id.clone()),
        None => references.clear(),
    }

    let own: HashSet<String> = own.iter().map(|a| a.to_ascii_lowercase()).collect();
    let mut seen = own.clone();
    let mut keep = |list: Vec<EmailAddress>| -> Vec<EmailAddress> {
        list.into_iter()
            .filter(|a| seen.insert(a.email.to_ascii_lowercase()))
            .collect()
    };
    let primary = if reply_to.is_empty() {
        from.clone()
    } else {
        reply_to
    };
    let (seed_to, seed_cc) = match mode {
        ReplyMode::Forward | ReplyMode::ForwardAttachment => (Vec::new(), Vec::new()),
        ReplyMode::Reply => {
            // Replying to one's own message goes to its recipients instead.
            let mut to_list = keep(primary);
            if to_list.is_empty() {
                to_list = keep(to.clone());
            }
            (to_list, Vec::new())
        }
        ReplyMode::ReplyAll => {
            let mut to_list = keep(primary);
            to_list.extend(keep(to.clone()));
            (to_list, keep(cc.clone()))
        }
    };

    // The original body, sanitized like the reading pane, never raw, with
    // its own pictures resolved (card ux-91, D89).
    let original_text = crate::charset::text_body(&message)
        .map(|t| t.replace("\r\n", "\n").trim_end().to_owned())
        .unwrap_or_default();
    let (body_html, complex) = match crate::charset::html_body(&message) {
        Some(html) if is_html_part(&message) => {
            let clean = crate::message::sanitize_original(&message, &html);
            let complex = is_complex_original(&clean);
            (clean, complex)
        }
        _ => (text_to_html(&original_text), false),
    };
    let original = QuotedOriginal {
        header_html: header_block(&from, message.date().as_ref(), &to, &cc, subject),
        body_html,
        body_text: original_text,
        complex,
    };

    Some(ReplySeed {
        to: seed_to,
        cc: seed_cc,
        subject: match mode {
            ReplyMode::Forward | ReplyMode::ForwardAttachment => prefixed(subject, "Fwd", &["Fw"]),
            _ => prefixed(subject, "Re", &[]),
        },
        in_reply_to: match mode {
            ReplyMode::Forward | ReplyMode::ForwardAttachment => Vec::new(),
            _ => message_id.into_iter().collect(),
        },
        references,
        original,
    })
}

/// The `Message-ID` of an original when it has exactly one, written as one id
/// in angle brackets that needs no normalizing (card ux-134, D116).
fn usable_message_id(message: &mail_parser::Message<'_>) -> Option<String> {
    let headers = message.headers();
    let mut fields = headers.all("Message-ID");
    let (Some(field), None) = (fields.next(), fields.next()) else {
        return None;
    };
    let value = std::str::from_utf8(field.raw_value()).ok()?.trim();
    let id = value.strip_prefix('<')?.strip_suffix('>')?;
    crate::mime::is_plain_id(id).then(|| id.to_owned())
}

fn is_html_part(message: &mail_parser::Message<'_>) -> bool {
    message
        .html_body()
        .next()
        .is_some_and(|part| matches!(part.kind(), mail_parser::PartKind::Html))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_draft_is_one_line_per_paragraph_with_spaces_kept() {
        let body = "<p>Hi Lan,</p><p></p><p>Item | 2026</p><p>Packing  material | 42,000,000</p>\
                    <p>a&amp;b&nbsp;&lt;c&gt;</p><p></p><p>-- </p><p>Minh<br>Operations</p>";
        assert_eq!(
            plain_draft_text(body, None),
            "Hi Lan,\n\nItem | 2026\nPacking  material | 42,000,000\na&b <c>\n\n-- \nMinh\nOperations"
        );
        let quote = Quote {
            html: String::new(),
            text: "> earlier".into(),
        };
        assert_eq!(
            plain_draft_text("<p>Yes</p>", Some(&quote)),
            "Yes\n\n> earlier"
        );
        assert_eq!(plain_draft_text("", Some(&quote)), "> earlier");
    }

    #[test]
    fn composer_html_keeps_only_simple_formatting() {
        let clean = sanitize_composed(
            "<p style=\"color:red\" class=\"x\">Hi <strong>there</strong> <img src=\"https://t.example.net/x\">\
             <a href=\"javascript:alert(1)\">bad</a> <a href=\"https://www.example.org/\" target=\"_blank\">ok</a></p>\
             <script>alert(1)</script><ul><li><p>one</p></li></ul>",
        );
        assert_eq!(
            clean,
            "<p>Hi <strong>there</strong> <a>bad</a> <a href=\"https://www.example.org/\">ok</a></p>\
             <ul><li><p>one</p></li></ul>"
        );
    }

    #[test]
    fn underline_survives_sanitizing_and_gives_plain_text() {
        let clean =
            sanitize_composed("<p>Call <u>before noon</u>, <u style=\"x:y\">please</u></p>");
        assert_eq!(clean, "<p>Call <u>before noon</u>, <u>please</u></p>");
        assert_eq!(html_to_text(&clean).trim(), "Call before noon, please");
    }

    #[test]
    fn plain_text_of_editor_output() {
        let html = sanitize_composed(
            "<p>Hello <strong>Bob</strong>,</p><p>Two &amp; three &lt;tags&gt;</p>\
             <ul><li><p>apples</p></li><li><p>pears</p><ol><li><p>green</p></li><li><p>red</p></li></ol></li></ul>\
             <p>See <a href=\"https://www.example.org/x\">the site</a> or \
             <a href=\"mailto:carol@example.org\">carol@example.org</a>.<br>Bye</p>\
             <blockquote><p>quoted</p><p>twice</p></blockquote><p></p>",
        );
        assert_eq!(
            html_to_text(&html),
            "Hello Bob,\n\nTwo & three <tags>\n\n- apples\n- pears\n   1. green\n   2. red\n\n\
             See the site <https://www.example.org/x> or carol@example.org.\nBye\n\n> quoted\n>\n> twice"
        );
    }

    #[test]
    fn plain_text_of_tiptap_output() {
        // As TipTap 3 produced it in the composer, trailing paragraph included.
        let html = sanitize_composed(
            "<p>Hello <strong>Carol</strong>,</p><ul><li><p><a target=\"_blank\" \
             rel=\"noopener noreferrer nofollow\" href=\"https://www.example.org/plan\">one</a></p></li>\
             <li><p>two</p></li></ul><p></p>",
        );
        assert!(!html.contains("target") && !html.contains("rel="), "{html}");
        assert_eq!(
            html_to_text(&html),
            "Hello Carol,\n\n- one <https://www.example.org/plan>\n- two"
        );
    }

    #[test]
    fn plain_text_of_preformatted_and_entities() {
        assert_eq!(
            html_to_text("<pre><code>a  b\n  c</code></pre><p>&#233;t&#xE9; x&nbsp;y &bogus;</p>"),
            "a  b\n  c\n\n\u{e9}t\u{e9} x y &bogus;"
        );
    }

    #[test]
    fn recipient_fields() {
        let parsed = parse_addresses(
            "bob@example.org, \"Jones, Carol\" <carol@example.org>; Dan <dan@example.net>,",
        )
        .unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[1].name.as_deref(), Some("Jones, Carol"));
        assert_eq!(parsed[1].email, "carol@example.org");
        assert_eq!(parsed[2].name.as_deref(), Some("Dan"));
        assert_eq!(parse_addresses("  ").unwrap(), Vec::new());
        assert_eq!(
            parse_addresses("bob@example.org, not an address")
                .unwrap_err()
                .entry,
            "not an address"
        );
        assert!(parse_addresses("a@b\r\nBcc: x@y").is_err());
        assert_eq!(
            format_addresses(&parsed),
            "bob@example.org, \"Jones, Carol\" <carol@example.org>, Dan <dan@example.net>"
        );
    }

    struct Fixed;
    impl Random for Fixed {
        fn fill_bytes(&self, buf: &mut [u8]) {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = u8::try_from(i).unwrap_or(0);
            }
        }
    }

    #[test]
    fn message_ids_use_the_sender_domain() {
        assert_eq!(
            new_message_id(&Fixed, "alice@example.test"),
            "000102030405060708090a0b0c0d0e0f@example.test"
        );
        assert!(new_message_id(&Fixed, "broken").ends_with("@nomailer.invalid"));
    }

    const ORIGINAL: &str = "From: \"Carol Jones\" <carol@example.org>\r\n\
        To: alice@example.test, Bob <bob@example.net>\r\nCc: dan@example.net, ALICE@example.test\r\n\
        Subject: Plans\r\nDate: Fri, 20 Nov 2026 09:00:00 +0000\r\n\
        Message-ID: <m2@example.org>\r\nIn-Reply-To: <m1@example.org>\r\n\
        References: <m0@example.org> <m1@example.org>\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/alternative; boundary=b\r\n\r\n\
        --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nLine one\r\n\r\nLine <two>\r\n\
        --b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
        <p onclick=\"x()\">Line one</p><img src=\"https://t.example.net/p.gif\"><script>bad()</script>\r\n--b--\r\n";

    /// A reply or forward names the message it carries, whatever that
    /// message's own headers hold (card ux-134, D116).
    #[test]
    fn a_hostile_original_cannot_name_another_message() {
        let ids = |headers: &str, mode| {
            let raw = format!(
                "From: x@evil.example\r\nSubject: Hi\r\n{headers}Content-Type: text/plain\r\n\r\nHi\r\n"
            );
            let seed = reply_seed(raw.as_bytes(), mode, &[]).unwrap();
            (seed.in_reply_to, seed.references)
        };
        let mine = "References: <mine@own.example>\r\n";
        for mode in [ReplyMode::Reply, ReplyMode::ReplyAll, ReplyMode::Forward] {
            // Already listed: still the last one.
            let (answers, chain) = ids(
                "Message-ID: <e3@evil.example>\r\nReferences: <e3@evil.example> <mine@own.example>\r\n",
                mode,
            );
            assert_eq!(chain, ["mine@own.example", "e3@evil.example"]);
            let reply = mode != ReplyMode::Forward;
            assert_eq!(answers.is_empty(), !reply);
            // No id that can be written as it is: no reference at all.
            for id in [
                "",
                "Message-ID: <>\r\n",
                "Message-ID: <mi ne@own.example>\r\n",
                "Message-ID: <mi\u{1}ne@own.example>\r\n",
                "Message-ID: <mi\r\n ne@own.example>\r\n",
                "Message-ID: <mine(x)@own.example>\r\n",
                "Message-ID: <<mine@own.example>\r\n",
                "Message-ID: <mine@own.example> <e@evil.example>\r\n",
                "Message-ID: <mine@own.example>\r\nMessage-ID: <e@evil.example>\r\n",
            ] {
                for chain in ["", mine, "In-Reply-To: <mine@own.example>\r\n"] {
                    assert_eq!(
                        ids(&format!("{id}{chain}"), mode),
                        (Vec::new(), Vec::new()),
                        "{id:?} {chain:?} {mode:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn reply_threads_and_quotes_sanitized_original() {
        let own = vec!["alice@example.test".to_owned()];
        let seed = reply_seed(ORIGINAL.as_bytes(), ReplyMode::Reply, &own).unwrap();
        assert_eq!(seed.subject, "Re: Plans");
        assert_eq!(seed.to.len(), 1);
        assert_eq!(seed.to[0].email, "carol@example.org");
        assert!(seed.cc.is_empty());
        assert_eq!(seed.in_reply_to, vec!["m2@example.org"]);
        assert_eq!(
            seed.references,
            vec!["m0@example.org", "m1@example.org", "m2@example.org"]
        );
        assert_eq!(
            seed.original.header_html,
            "<hr><p><strong>From:</strong> Carol Jones &lt;carol@example.org&gt;<br>\
             <strong>Sent:</strong> Friday, 20 November 2026 09:00<br>\
             <strong>To:</strong> alice@example.test; Bob &lt;bob@example.net&gt;<br>\
             <strong>Cc:</strong> dan@example.net; ALICE@example.test<br>\
             <strong>Subject:</strong> Plans</p>"
        );
        let html = seed.original.body_html.to_ascii_lowercase();
        assert!(html.contains("line one"));
        for bad in ["onclick", "<script", "bad()"] {
            assert!(!html.contains(bad), "{bad} survived: {html}");
        }
        assert!(!seed.original.complex);
        assert_eq!(seed.original.body_text, "Line one\n\nLine <two>");
        // A simple original is all in the body; the header block is a fixed
        // point of the composer's sanitizer.
        let (body, quote) = seed.original.draft_parts();
        assert!(quote.is_none());
        assert_eq!(
            body,
            format!(
                "{}<p>Line one</p><img data-original-src=\"https://t.example.net/p.gif\">",
                seed.original.header_html
            )
        );
        assert_eq!(sanitize_composed(&body), body);
        assert_eq!(
            html_to_text(&body),
            "________________________________\n\nFrom: Carol Jones <carol@example.org>\n\
             Sent: Friday, 20 November 2026 09:00\nTo: alice@example.test; Bob <bob@example.net>\n\
             Cc: dan@example.net; ALICE@example.test\nSubject: Plans\n\nLine one"
        );
    }

    #[test]
    fn reply_all_drops_own_addresses_and_duplicates() {
        let own = vec!["alice@example.test".to_owned()];
        let seed = reply_seed(ORIGINAL.as_bytes(), ReplyMode::ReplyAll, &own).unwrap();
        let to: Vec<&str> = seed.to.iter().map(|a| a.email.as_str()).collect();
        let cc: Vec<&str> = seed.cc.iter().map(|a| a.email.as_str()).collect();
        assert_eq!(to, vec!["carol@example.org", "bob@example.net"]);
        assert_eq!(cc, vec!["dan@example.net"]);
        assert_eq!(seed.subject, "Re: Plans");
    }

    #[test]
    fn forward_keeps_references_without_in_reply_to() {
        let seed = reply_seed(ORIGINAL.as_bytes(), ReplyMode::Forward, &[]).unwrap();
        assert_eq!(seed.subject, "Fwd: Plans");
        assert!(seed.to.is_empty() && seed.in_reply_to.is_empty());
        assert_eq!(
            seed.references.last().map(String::as_str),
            Some("m2@example.org")
        );
        // The same block as a reply: no "Forwarded message" line.
        let reply = reply_seed(ORIGINAL.as_bytes(), ReplyMode::Reply, &[]).unwrap();
        assert_eq!(seed.original, reply.original);
    }

    #[test]
    fn existing_prefixes_are_not_repeated() {
        assert_eq!(prefixed("RE: x", "Re", &[]), "RE: x");
        assert_eq!(prefixed("Fw: x", "Fwd", &["Fw"]), "Fw: x");
        assert_eq!(prefixed("Re: x", "Fwd", &["Fw"]), "Fwd: Re: x");
    }

    #[test]
    fn plain_text_original_is_escaped_in_the_quote() {
        let raw = "From: carol@example.org\r\nSubject: Hi\r\nContent-Type: text/plain\r\n\r\n<b>not html</b>\r\nnext\r\n";
        let seed = reply_seed(raw.as_bytes(), ReplyMode::Reply, &[]).unwrap();
        assert_eq!(
            seed.original.body_html,
            "<p>&lt;b&gt;not html&lt;/b&gt;<br>next</p>"
        );
        assert!(!seed.original.complex);
        // No date and no recipients: those lines are left out.
        assert_eq!(
            seed.original.header_html,
            "<hr><p><strong>From:</strong> carol@example.org<br><strong>Subject:</strong> Hi</p>"
        );
        let (body, quote) = seed.original.draft_parts();
        assert!(quote.is_none());
        assert_eq!(sanitize_composed(&body), body);
        assert_eq!(seed.in_reply_to, Vec::<String>::new());
    }

    #[test]
    fn plain_text_paragraphs_split_at_blank_lines() {
        assert_eq!(
            text_to_html("Hi,\r\n\r\nline one\nline two\n\n\n\nBye\n"),
            "<p>Hi,</p><p>line one<br>line two</p><p>Bye</p>"
        );
    }

    #[test]
    fn sent_line_names_the_weekday() {
        let date = |year, month, day| mail_parser::DateTime {
            year,
            month,
            day,
            hour: 9,
            minute: 12,
            second: 0,
            tz_before_gmt: false,
            tz_hour: 7,
            tz_minute: 0,
        };
        assert_eq!(
            sent_line(&date(2026, 11, 25)).as_deref(),
            Some("Wednesday, 25 November 2026 09:12")
        );
        assert_eq!(
            sent_line(&date(2024, 2, 29)).as_deref(),
            Some("Thursday, 29 February 2024 09:12")
        );
        assert_eq!(
            sent_line(&date(2000, 1, 1)).as_deref(),
            Some("Saturday, 1 January 2000 09:12")
        );
        assert_eq!(sent_line(&date(2026, 13, 1)), None);
        assert_eq!(sent_line(&date(2026, 2, 29)), None);
        assert_eq!(sent_line(&date(2026, 4, 31)), None);
    }

    #[test]
    fn header_values_are_escaped() {
        let from = [EmailAddress {
            name: Some("<b>Eve</b> & co".into()),
            email: "eve@example.test".into(),
        }];
        let html = header_block(&from, None, &[], &[], "<script>x</script>\r\nnext");
        assert_eq!(
            html,
            "<hr><p><strong>From:</strong> &lt;b&gt;Eve&lt;/b&gt; &amp; co &lt;eve@example.test&gt;<br>\
             <strong>Subject:</strong> &lt;script&gt;x&lt;/script&gt;  next</p>"
        );
        assert_eq!(sanitize_composed(&html), html);
    }

    const NEWSLETTER: &str = "From: News <news@example.test>\r\nTo: alice@example.test\r\n\
        Subject: Offers\r\nDate: Wed, 25 Nov 2026 06:30:00 +0700\r\nMIME-Version: 1.0\r\n\
        Content-Type: text/html; charset=utf-8\r\n\r\n\
        <table width=\"600\" align=\"center\"><tr><td bgcolor=\"#1e3a5f\">Harbor</td></tr>\
        <tr><td><table><tr><td>Pallets</td><td>Film</td></tr></table></td></tr></table>\r\n";

    #[test]
    fn a_complex_original_keeps_its_body_as_the_quote() {
        let seed = reply_seed(NEWSLETTER.as_bytes(), ReplyMode::Reply, &[]).unwrap();
        assert!(seed.original.complex);
        assert!(
            seed.original
                .header_html
                .contains("<strong>Sent:</strong> Wednesday, 25 November 2026 06:30")
        );
        let (body, quote) = seed.original.draft_parts();
        assert_eq!(body, seed.original.header_html);
        let quote = quote.unwrap();
        assert_eq!(quote.html, seed.original.body_html);
        assert!(quote.html.contains("bgcolor"), "{}", quote.html);
        // Sent below the header block, as before.
        let html = outgoing_html(&body, Some(&quote));
        assert!(html.contains("Offers</p><br><table"), "{html}");
        // Edit original: the editor's version keeps the text, not the layout.
        let editable = sanitize_for_editor(&quote.html);
        assert!(editable.contains("Harbor") && editable.contains("Pallets"));
        assert!(
            !editable.contains("bgcolor") && !editable.contains("width"),
            "{editable}"
        );
    }

    const PICTURE: &str = "From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
        Subject: Logo\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/related; boundary=r\r\n\r\n\
        --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
        <p>Our logo:</p><img src=\"cid:logo@example.org\" alt=\"Logo\"><img src=\"https://t.example.net/x.png\">\r\n\
        --r\r\nContent-Type: image/png\r\nContent-ID: <logo@example.org>\r\n\
        Content-Transfer-Encoding: base64\r\n\r\niVBORw0KGgphYmNk\r\n--r--\r\n";

    #[test]
    fn the_originals_pictures_are_carried_and_sent_inline() {
        let seed = reply_seed(PICTURE.as_bytes(), ReplyMode::Forward, &[]).unwrap();
        let picture = "data:image/png;base64,iVBORw0KGgphYmNk";
        assert!(
            seed.original.body_html.contains(picture),
            "{}",
            seed.original.body_html
        );
        assert!(!seed.original.complex);
        let (body, _) = seed.original.draft_parts();
        // The editor gets the picture, and the composer's sanitizer keeps it.
        assert!(body.contains(picture), "{body}");
        let saved = sanitize_composed(&body);
        assert!(saved.contains(picture), "{saved}");
        let (html, parts) = inline_images(&outgoing_html(&saved, None), "m1@example.test");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].content_type, "image/png");
        assert_eq!(parts[0].data, b"\x89PNG\r\n\x1a\nabcd");
        assert!(
            html.contains("src=\"cid:image1.m1@example.test\""),
            "{html}"
        );
        assert!(!html.contains("data:"));
    }

    // ---- the original's remote pictures (card ux-134, D115) ----------------

    /// A forward of an HTML mail with `html` as its body: what is stored as
    /// the draft, and the HTML that is sent after a save.
    fn forwarded(html: &str) -> (QuotedOriginal, String) {
        let raw = format!(
            "From: Shop <shop@example.org>\r\nTo: alice@example.test\r\nSubject: Offers\r\n\
             MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"
        );
        let seed = reply_seed(raw.as_bytes(), ReplyMode::Forward, &[]).unwrap();
        let (body, quote) = seed.original.draft_parts();
        let saved = sanitize_composed(&body);
        let (sent, parts) =
            inline_images(&outgoing_html(&saved, quote.as_ref()), "m1@example.test");
        assert!(parts.is_empty());
        (seed.original, sent)
    }

    #[test]
    fn a_simple_originals_remote_picture_is_sent_as_a_link() {
        let (original, sent) = forwarded(
            "<p>Hi</p><img src=\"https://img.example.test/a.png?x=1&amp;y=2\" alt=\"Logo\" width=\"120\" height=\"40\">",
        );
        assert!(!original.complex);
        assert!(
            sent.contains(
                "<img src=\"https://img.example.test/a.png?x=1&amp;y=2\" alt=\"Logo\" width=\"120\" height=\"40\">"
            ),
            "{sent}"
        );
    }

    #[test]
    fn a_complex_originals_remote_pictures_are_sent_as_links() {
        let (original, sent) = forwarded(
            "<style>.hero{background-image:url(https://img.example.test/hero.png)}</style>\
             <table align=\"center\"><tr><td class=\"hero\" style=\"background:url('https://img.example.test/bg.png')\">\
             <img src=\"https://img.example.test/a.png\" alt=\"Pallet\" width=\"300\"></td></tr></table>",
        );
        assert!(original.complex);
        for kept in [
            "hero.png",
            "bg.png",
            "src=\"https://img.example.test/a.png\"",
            "width=\"300\"",
        ] {
            assert!(sent.contains(kept), "{kept}: {sent}");
        }
    }

    #[test]
    fn every_remote_address_is_sent_over_https_and_trackers_are_not() {
        let html = "<img src=\"http://img.example.test/b.png\"><img src=\"//img.example.test/c.png\">\
             <img src=\"https://open.example.test/o.gif\" width=\"1\" height=\"1\">\
             <img src=\"https://mailtrack.io/t.png\" width=\"300\"><img src=\"file:///x.png\"><img src=\"x.png\">";
        for html in [
            html.to_owned(),
            format!("<table align=\"center\"><tr><td>{html}</td></tr></table>"),
        ] {
            let (_, sent) = forwarded(&html);
            assert!(
                sent.contains("src=\"https://img.example.test/b.png\""),
                "{sent}"
            );
            assert!(
                sent.contains("src=\"https://img.example.test/c.png\""),
                "{sent}"
            );
            for gone in [
                "http://",
                "open.example.test",
                "mailtrack.io",
                "file:",
                "x.png",
                "data-original",
            ] {
                assert!(!sent.contains(gone), "{gone}: {sent}");
            }
        }
    }

    #[test]
    fn a_simple_originals_picture_keeps_the_size_it_is_shown_in() {
        for (attributes, width, height) in [
            ("style=\"width:200px;height:50px\"", Some(200), Some(50)),
            ("width=\"200px\" height=\"50.5\"", Some(200), Some(51)),
            // The style wins, as in a browser.
            (
                "width=\"600\" height=\"300\" style=\"width:200PX;height:auto\"",
                Some(200),
                None,
            ),
            (
                "width=\"600\" height=\"200\" style=\"max-width:300px\"",
                Some(300),
                Some(100),
            ),
            (
                "width=\"600\" style=\"max-width: 300px !important\"",
                Some(300),
                None,
            ),
            ("width=\"200\" style=\"max-width:300px\"", Some(200), None),
            // A percentage says nothing here; the attribute stays.
            (
                "width=\"600\" style=\"width:100%;max-width:300px\"",
                Some(300),
                None,
            ),
            ("width=\"100%\"", None, None),
            ("width=\"1e2\" height=\"-5\"", None, None),
            ("width=\"0.2\" height=\"99999\"", None, None),
        ] {
            let (original, sent) = forwarded(&format!(
                "<p>Hi</p><img src=\"https://img.example.test/a.png\" {attributes}>"
            ));
            assert!(!original.complex, "{attributes}");
            let tag = &sent[sent.find("<img").unwrap()..];
            let tag = &tag[..tag.find('>').unwrap()];
            for (name, value) in [("width", width), ("height", height)] {
                assert_eq!(
                    attribute(tag, name),
                    value.map(|v: u32| v.to_string()),
                    "{attributes}: {tag}"
                );
            }
            assert!(!tag.contains("style"), "{tag}");
        }
    }

    #[test]
    fn white_space_around_a_pictures_address_is_removed() {
        let picture = "<img src=\" \thttps://img.example.test/a.png\n\" alt=\"A\">";
        for html in [
            picture.to_owned(),
            format!("<table align=\"center\"><tr><td>{picture}</td></tr></table>"),
        ] {
            let (original, sent) = forwarded(&html);
            assert!(
                sent.contains("src=\"https://img.example.test/a.png\""),
                "{sent}"
            );
            if original.complex {
                let blocked = block_remote_pictures(&original.body_html);
                assert!(!blocked.contains("img.example.test"), "{blocked}");
            }
        }
    }

    #[test]
    fn addresses_with_a_password_are_left_out_and_port_80_is_dropped() {
        let html = "<img src=\"https://user:pw@img.example.test/a.png\">\
             <img src=\"http://user@img.example.test/b.png\">\
             <img src=\"//user:pw@img.example.test/c.png\">\
             <img src=\"http://img.example.test:80/d.png?t=1:80\">\
             <img src=\"http://img.example.test:8080/e.png\">\
             <img src=\"https://img.example.test/f@2x.png\">\
             <p style=\"background-image:url(https://user:pw@img.example.test/g.png)\">x</p>\
             <p style=\"background-image:url(http://img.example.test:80/h.png)\">x</p>";
        for html in [
            html.to_owned(),
            format!("<table align=\"center\"><tr><td>{html}</td></tr></table>"),
        ] {
            let (original, sent) = forwarded(&html);
            assert!(!sent.contains("user"), "{sent}");
            for kept in [
                "https://img.example.test/d.png?t=1:80",
                "https://img.example.test:8080/e.png",
                "https://img.example.test/f@2x.png",
            ] {
                assert!(sent.contains(kept), "{kept}: {sent}");
            }
            if original.complex {
                assert!(
                    sent.contains("url(https://img.example.test/h.png)"),
                    "{sent}"
                );
            }
        }
        let marked = "<img data-original-src=\"https://user:pw@img.example.test/a.png\">";
        assert_eq!(sanitize_composed(marked), "");
    }

    #[test]
    fn the_draft_holds_a_remote_picture_without_a_source() {
        let (original, _) =
            forwarded("<p>Hi</p><img src=\"https://img.example.test/a.png\" alt=\"Logo\">");
        let (body, _) = original.draft_parts();
        let marked = "<img data-original-src=\"https://img.example.test/a.png\" alt=\"Logo\">";
        assert!(body.contains(marked), "{body}");
        // Saving keeps it, any number of times.
        assert_eq!(sanitize_composed(&body), body);
        // The plain-text part does not mention it.
        assert!(!html_to_text(&body).contains("Logo"));
        // Edit original gives the editor the same form.
        let quote = "<table align=\"center\"><tr><td><img src=\"https://img.example.test/a.png\" alt=\"Logo\"></td></tr></table>";
        assert!(sanitize_for_editor(quote).contains(marked));
    }

    #[test]
    fn only_a_marked_https_picture_is_kept_and_never_in_a_signature() {
        // A pasted remote picture is still dropped.
        assert_eq!(
            sanitize_composed("<img src=\"https://img.example.test/a.png\">"),
            ""
        );
        for bad in [
            "http://img.example.test/a.png",
            "//img.example.test/a.png",
            "javascript:alert(1)",
            "data:image/svg+xml,x",
            "https://",
            "https://mailtrack.io/p.png",
            "a.png",
            "",
        ] {
            let html = format!("<p><img data-original-src=\"{bad}\"></p>");
            assert_eq!(sanitize_composed(&html), "<p></p>", "{bad}");
        }
        let good = "<p>a<img data-original-src=\"https://img.example.test/a.png\"></p>";
        assert_eq!(sanitize_signature_html(good), "<p>a</p>");
        assert_eq!(
            sanitize_composed(
                "<span data-original-src=\"https://img.example.test/a.png\">a</span>"
            ),
            "<span>a</span>"
        );
        // A picture the message carries wins over an address beside it.
        let both = format!(
            "<img src=\"{}\" data-original-src=\"https://img.example.test/a.png\" alt=\"x\">",
            pixel_url()
        );
        let kept = sanitize_composed(&both);
        assert!(
            kept.contains("data:image/png") && !kept.contains("img.example.test"),
            "{kept}"
        );
        assert!(kept.ends_with(" alt=\"x\">"), "{kept}");
    }

    #[test]
    fn a_pictures_address_and_text_cannot_add_markup() {
        let html = "<p><img data-original-src=\"https://img.example.test/a.png?&quot; onerror=&quot;x()&quot; <script>\" \
             onerror=\"x()\" alt=\"&quot; src=&quot;https://img.example.test/b.png&quot; <img src=x>\"></p>";
        let saved = sanitize_composed(html);
        assert_eq!(sanitize_composed(&saved), saved);
        let (sent, _) = inline_images(&saved, "m@x.test");
        // One element, whose only attributes are `src` and `alt`.
        let tag = &sent["<p><".len()..];
        let tag = &tag[..serialized_tag_end(tag).unwrap()];
        assert_eq!(tag.matches('"').count(), 4, "{sent}");
        assert!(
            tag.starts_with("img src=\"https://img.example.test/a.png?"),
            "{sent}"
        );
        assert!(sent.ends_with("\"></p>"), "{sent}");
    }

    #[test]
    fn a_blocked_quote_shows_boxes_and_holds_no_picture_address() {
        let html = "<table><tr><td><img src=\"https://img.example.test/a.png\" alt=\"A\" width=\"300\" height=\"90\">\
             <img class=\"m\" src=\"https://img.example.test/b.png\" style=\"display:none;width:24px\">\
             <img src=\"data:image/png;base64,AAAA\">it's</td></tr></table>";
        let blocked = block_remote_pictures(html);
        assert!(!blocked.contains("img.example.test"), "{blocked}");
        assert!(blocked.contains("width='300' height='90'") && blocked.contains("image blocked"));
        assert!(blocked.contains("width='24' height='24'"), "{blocked}");
        assert!(
            blocked.contains("style=\"display:none;width:24px\""),
            "{blocked}"
        );
        assert!(
            blocked.contains("src=\"data:image/png;base64,AAAA\">it's</td>"),
            "{blocked}"
        );
        assert_eq!(blocked.matches("image blocked").count(), 1);
    }

    #[test]
    fn a_quotes_pictures_go_out_inline_too() {
        let quote = Quote {
            html: "<table bgcolor=\"#000\"><tr><td><img src=\"data:image/png;base64,iVBORw0KGgphYmNk\"></td></tr></table>".into(),
            text: String::new(),
        };
        let (html, parts) = inline_images(&outgoing_html("<p>a</p>", Some(&quote)), "m@x.test");
        assert_eq!(parts.len(), 1);
        assert!(html.contains("cid:image1.m@x.test") && !html.contains("data:"));
    }

    #[test]
    fn img_in_attribute_values_or_style_sheets_is_not_a_picture() {
        let pic = "data:image/png;base64,iVBORw0KGgphYmNk";
        let html = format!(
            "<p title=\"it's <img src=&quot;{pic}&quot;>\">a</p><style>/* <img src=\"{pic}\"> */ p{{}}</style>\
             <img src=\"{pic}\"><p>end</p>"
        );
        let (out, parts) = inline_images(&html, "m@x.test");
        assert_eq!(parts.len(), 1);
        assert_eq!(out.matches("cid:").count(), 1, "{out}");
        assert!(
            out.ends_with("<img src=\"cid:image1.m@x.test\"><p>end</p>"),
            "{out}"
        );
        // A tag that never closes is copied, without a `>` added.
        let (out, parts) = inline_images("<p>a</p><img src=\"x", "m@x.test");
        assert!(parts.is_empty());
        assert_eq!(out, "<p>a</p><img src=\"x");
    }

    #[test]
    fn a_quote_in_an_attribute_does_not_hide_the_next_tags() {
        assert!(is_complex_original(
            "<p title=\"it's\">a</p><table><tr><td><table></table></td></tr></table>"
        ));
    }

    #[test]
    fn ordinary_mail_is_simple() {
        for html in [
            "<p>Hi</p><ul><li>one</li></ul>",
            "<table border=\"1\"><tr><td>a</td><td>b</td></tr></table>",
            "<style>p.MsoNormal{margin:0}</style><div class=\"x\"><p class=\"MsoNormal\">Hi</p></div>",
            "<table bgcolor=\"#FFFFFF\"><tr><td style=\"background-color: white\">a</td></tr></table>",
            "<p style=\"float: none; position: relative; display: block\">a</p>",
            "<p title=\"<table><table>\">quoted</p>",
            "<table></table><table></table><table></table><table></table>",
        ] {
            assert!(!is_complex_original(html), "{html}");
        }
    }

    #[test]
    fn layout_mail_is_complex() {
        for html in [
            "<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>",
            "<table align=\"center\"><tr><td>x</td></tr></table>",
            "<table><tr><td bgcolor=\"#1e3a5f\">x</td></tr></table>",
            "<div style=\"background-color:#f2efe8\">x</div>",
            "<div style=\"background: url(data:image/png;base64,AA)\">x</div>",
            "<div style=\"float:left\">x</div>",
            "<div style=\"display: flex\">x</div>",
            "<div style=\"position:absolute\">x</div>",
            "<style>@media (max-width: 600px) { .a { width: 100% } }</style><p>x</p>",
            "<table></table><table></table><table></table><table></table><table></table>",
            "<p>shown</p><p hidden=\"\">hidden</p>",
        ] {
            assert!(is_complex_original(html), "{html}");
        }
    }

    #[test]
    fn the_editor_gets_structure_but_nothing_unsafe() {
        let clean = sanitize_for_editor(
            "<style>p{color:red}</style><div class=\"scope\" onclick=\"x()\"><div>one</div><section>two</section></div>\
             <script>bad()</script><img src=\"https://t.example.net/p.gif\"><img src=\"cid:x\">\
             <a href=\"javascript:alert(1)\">j</a><font color=\"red\">red</font><h5>five</h5>\
             <iframe src=\"https://x.test/\"></iframe><form><input value=\"v\"></form>",
        );
        assert_eq!(
            clean,
            "<div><div>one</div><section>two</section></div>\
             <img data-original-src=\"https://t.example.net/p.gif\"><a>j</a>red<h5>five</h5>"
        );
    }

    #[test]
    fn outgoing_parts_include_the_quote() {
        let quote = Quote {
            html: "<blockquote>q</blockquote>".into(),
            text: "> q".into(),
        };
        let html = outgoing_html("<p>a</p>", Some(&quote));
        assert!(html.starts_with("<!doctype html>") && html.contains("<p>a</p><br><blockquote>q"));
        assert_eq!(outgoing_text("<p>a</p>", Some(&quote)), "a\n\n> q");
        assert_eq!(outgoing_text("", Some(&quote)), "> q");
    }

    // ---- pictures and styles (card p2-sig-01) -----------------------------

    /// A one-pixel PNG.
    const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn pixel_url() -> String {
        format!("data:image/png;base64,{PIXEL}")
    }

    #[test]
    fn data_pictures_are_kept_and_others_dropped() {
        let html = format!(
            "<p>A<img src=\"{}\" alt=\"Logo\" width=\"120\" height=\"40\" onerror=\"x()\"></p>\
             <p><img src=\"https://tracker.example.test/p.gif\" alt=\"remote\">\
             <img src=\"Sig_files/image001.png\" alt=\"relative\">\
             <img src=\"data:image/svg+xml;base64,PHN2Zz4=\" alt=\"svg\">\
             <img src=\"cid:part@example.test\" alt=\"cid\"></p>",
            pixel_url()
        );
        let clean = sanitize_composed(&html);
        assert!(clean.contains(&pixel_url()), "{clean}");
        assert!(clean.contains("alt=\"Logo\""));
        assert!(clean.contains("width=\"120\""));
        assert!(!clean.contains("onerror"));
        for gone in ["tracker", "relative", "svg", "cid", "remote"] {
            assert!(!clean.contains(gone), "{gone} in {clean}");
        }
        assert_eq!(clean.matches("<img").count(), 1, "{clean}");
    }

    #[test]
    fn picture_size_attributes_must_be_plain_numbers() {
        let html = format!(
            "<img src=\"{}\" width=\"100%\" height=\"99999\">",
            pixel_url()
        );
        let clean = sanitize_composed(&html);
        assert!(
            !clean.contains("width") && !clean.contains("height"),
            "{clean}"
        );
    }

    #[test]
    fn oversized_pictures_are_dropped() {
        let big = "A".repeat((MAX_INLINE_IMAGE_BYTES + 3) / 3 * 4 + 8);
        let html = format!("<p>x<img src=\"data:image/png;base64,{big}\"></p>");
        assert_eq!(sanitize_signature_html(&html), "<p>x</p>");
        assert!(
            data_image_within(
                &format!("data:image/png;base64,{big}"),
                MAX_INLINE_IMAGE_BYTES
            )
            .is_none()
        );
        // A message body takes larger pictures (p4-18), up to its own limit.
        assert_eq!(sanitize_composed(&html), html);
        let huge = "A".repeat((MAX_BODY_PICTURE_BYTES + 3) / 3 * 4 + 8);
        let html = format!("<p>x<img src=\"data:image/png;base64,{huge}\"></p>");
        assert_eq!(sanitize_composed(&html), "<p>x</p>");
    }

    #[test]
    fn the_pictures_of_a_body_are_capped_together() {
        let one = "A".repeat(MAX_BODY_PICTURE_BYTES / 3 * 4);
        let html: String = (0..5)
            .map(|_| format!("<img src=\"data:image/png;base64,{one}\">"))
            .collect();
        let clean = sanitize_composed(&format!("<p>{html}</p>"));
        assert_eq!(clean.matches("<img").count(), 4);
    }

    #[test]
    fn rich_formatting_is_kept() {
        let html = "<p style=\"text-align: center; margin-left: 40px; color: red\">\
            <span style=\"font-family: 'Times New Roman', Georgia, serif; font-size: 14pt; \
            color: #c00000; background-color: #ffff00\">x</span></p>\
            <h2 style=\"text-align: RIGHT\">h</h2><ul><li style=\"margin-left: 80px\">i</li></ul>";
        assert_eq!(
            sanitize_composed(html),
            "<p style=\"text-align: center; margin-left: 40px\">\
             <span style=\"font-family: 'Times New Roman', Georgia, serif; font-size: 14pt; \
             color: #c00000; background-color: #ffff00\">x</span></p>\
             <h2 style=\"text-align: right\">h</h2><ul><li style=\"margin-left: 80px\">i</li></ul>"
        );
    }

    #[test]
    fn the_editors_own_output_passes_unchanged_in_substance() {
        // As WebKit serializes TipTap's document (seen in the e2e tests).
        let html = "<p style=\"text-align: center; margin-left: 80px;\"><span style=\"color: rgb(192, 0, 0); \
            font-size: 14pt; font-family: Georgia, serif; background-color: rgb(255, 255, 0);\">x</span></p>\
            <table border=\"1\" cellpadding=\"6\" style=\"border-collapse: collapse; min-width: 75px;\">\
            <colgroup><col style=\"min-width: 25px;\"></colgroup><tbody><tr>\
            <th colspan=\"1\" rowspan=\"1\"><p>Time</p></th></tr></tbody></table>";
        assert_eq!(
            sanitize_composed(html),
            "<p style=\"text-align: center; margin-left: 80px\"><span style=\"color: rgb(192, 0, 0); \
             font-size: 14pt; font-family: Georgia, serif; background-color: rgb(255, 255, 0)\">x</span></p>\
             <table border=\"1\" cellpadding=\"6\" style=\"border-collapse: collapse; min-width: 75px\">\
             <colgroup><col style=\"min-width: 25px\"></colgroup><tbody><tr>\
             <th colspan=\"1\" rowspan=\"1\"><p>Time</p></th></tr></tbody></table>"
        );
    }

    #[test]
    fn hostile_formatting_is_removed() {
        for style in [
            "font-family: x;background:url(https://t.example.net/x)",
            "font-family: \"a\\\" b\"",
            "font-family: url(https://t.example.net/f)",
            "font-family: a</style>",
            "text-align: expression(alert(1))",
            "margin-left: 9999px",
            "margin-left: -40px",
            "margin-left: 4em",
            "background-color: url(x)",
            "position: fixed",
        ] {
            let clean = sanitize_composed(&format!(
                "<p style=\"{style}\"><span style=\"{style}\">x</span></p>"
            ));
            assert!(!clean.contains("url("), "{style}: {clean}");
            assert!(!clean.contains("expression"), "{style}: {clean}");
            assert!(
                !clean.contains("9999") && !clean.contains("-40") && !clean.contains("4em"),
                "{style}: {clean}"
            );
            assert!(
                !clean.contains("position") && !clean.contains("</style"),
                "{style}: {clean}"
            );
        }
        // Only `span` carries text styles; blocks carry only layout.
        assert_eq!(
            sanitize_composed(
                "<p style=\"color: red\">a</p><span style=\"text-align: center\">b</span>"
            ),
            "<p>a</p><span>b</span>"
        );
    }

    #[test]
    fn simple_tables_are_kept() {
        let html = "<table border=\"1\" cellpadding=\"6\" cellspacing=\"99\" \
            style=\"border-collapse: collapse; min-width: 300px; position: absolute\" onclick=\"x\">\
            <colgroup><col style=\"width: 120px\"></colgroup><tbody>\
            <tr><th colspan=\"2\" style=\"min-width: 25px\">Head</th></tr>\
            <tr><td rowspan=\"0\">a</td><td colspan=\"500\">b</td></tr></tbody></table>";
        assert_eq!(
            sanitize_composed(html),
            "<table border=\"1\" cellpadding=\"6\" style=\"border-collapse: collapse; min-width: 300px\">\
             <colgroup><col style=\"width: 120px\"></colgroup><tbody>\
             <tr><th colspan=\"2\" style=\"min-width: 25px\">Head</th></tr>\
             <tr><td>a</td><td>b</td></tr></tbody></table>"
        );
    }

    #[test]
    fn table_properties_survive_the_allow_list() {
        // What the composer writes for a table since card ux-97 (D96).
        let html = "<table border=\"0\" cellpadding=\"10\" align=\"center\" \
            style=\"border-collapse: collapse; width: 470px; border: 1px solid #a5a5a5; margin-left: auto; margin-right: auto\">\
            <colgroup><col style=\"width: 210px\"><col style=\"width: 260px\"></colgroup><tbody>\
            <tr><th colspan=\"2\" style=\"width: 470px; background-color: #deebf7; border: none\"><p>Head</p></th></tr>\
            <tr><td rowspan=\"2\" style=\"width: 210px; vertical-align: middle\"><p>a</p></td>\
            <td style=\"width: 260px; border: 1px solid #44546a\"><p>b</p></td></tr>\
            <tr><td><p>c</p></td></tr></tbody></table>";
        assert_eq!(sanitize_composed(html), html);
    }

    #[test]
    fn table_styles_outside_the_allow_list_are_removed() {
        assert_eq!(
            sanitize_composed(
                "<table align=\"right\" style=\"margin-left: 40px; border: 5px dashed red\"><tbody><tr>\
                 <td style=\"background-color: url(x); background: #fff; vertical-align: baseline; border: 2px solid rgb(1,2,3); padding: 9px\">x</td>\
                 <td data-colwidth=\"80\" style=\"background-color: rgb(255, 242, 204); border: 1px dotted #000\">y</td>\
                 </tr></tbody></table>"
            ),
            "<table><tbody><tr><td style=\"border: 2px solid rgb(1,2,3)\">x</td>\
             <td style=\"background-color: rgb(255, 242, 204)\">y</td></tr></tbody></table>"
        );
    }

    #[test]
    fn table_attributes_cannot_carry_script_urls_or_overlays() {
        let dirty = "<table align=\"center\" onclick=\"x()\" background=\"https://t.example/p\" \
            style=\"position: fixed; top: 0; width: -5px; border: 1px solid url(https://t.example/x); \
            background-image: url(https://t.example/y); behavior: url(x); margin-left: expression(alert(1))\">\
            <tbody><tr><td colspan=\"1000\" rowspan=\"-1\" onmouseover=\"x()\" \
            style=\"background-color: expression(alert(1)); border: 1px solid #000 url(x); \
            width: -1px; position: absolute; z-index: 9; vertical-align: top\">x</td>\
            <td colspan=\"2\" style=\"@import url(x); background-color: #fff\">y</td></tr></tbody></table>";
        let clean = sanitize_composed(dirty);
        assert_eq!(
            clean,
            "<table align=\"center\"><tbody><tr><td style=\"vertical-align: top\">x</td>\
             <td colspan=\"2\" style=\"background-color: #fff\">y</td></tr></tbody></table>"
        );
        let lower = clean.to_ascii_lowercase();
        for bad in [
            "url(",
            "expression",
            "position",
            "onclick",
            "@import",
            "javascript:",
        ] {
            assert!(!lower.contains(bad), "{bad} survived");
        }
        // The same rules apply to the original of a reply.
        assert!(
            !sanitize_for_editor(dirty)
                .to_ascii_lowercase()
                .contains("url(")
        );
    }

    #[test]
    fn a_plain_draft_drops_remote_pictures_and_keeps_vietnamese() {
        let body = "<p>Xin chào Bình</p><p><img src=\"https://t.example/p.png\" alt=\"pixel\"></p>\
                    <p>Tiếng Việt &#7897; &amp; &lt;b&gt;</p>";
        let text = plain_draft_text(body, None);
        assert_eq!(text, "Xin chào Bình\n\nTiếng Việt ộ & <b>");
        assert!(!text.contains("t.example") && !text.contains("pixel"));
    }

    #[test]
    fn plain_borders_only() {
        assert!(is_plain_border("none"));
        assert!(is_plain_border("1px solid #a5a5a5"));
        assert!(is_plain_border("3px solid rgb(1, 2, 3)"));
        assert!(!is_plain_border("4px solid #000"));
        assert!(!is_plain_border("1px dashed #000"));
        assert!(!is_plain_border("1px solid red"));
        assert!(!is_plain_border("1px solid #000 inset"));
    }

    #[test]
    fn tables_become_lines_of_tab_separated_cells() {
        let html = "<p>Plan:</p><table><tbody><tr><th>Time</th><th>Task</th></tr>\
            <tr><td>07:00</td><td>Shelving <b>aisle 3</b></td></tr>\
            <tr><td><p>09:00</p></td><td></td></tr></tbody></table><p>Thanks</p>";
        assert_eq!(
            html_to_text(html),
            "Plan:\n\nTime\tTask\n07:00\tShelving aisle 3\n09:00\n\nThanks"
        );
    }

    #[test]
    fn data_image_reads_type_and_bytes() {
        let (kind, data) = data_image(&pixel_url()).unwrap();
        assert_eq!(kind, "image/png");
        assert_eq!(&data[..4], b"\x89PNG");
        assert!(data_image("data:image/png,raw").is_none(), "not base64");
        assert!(data_image("data:text/html;base64,PGI+").is_none());
        assert!(data_image("data:image/png;base64,@@@@").is_none());
        assert!(data_image("DATA:IMAGE/JPEG;BASE64,/9j/").is_some());
    }

    #[test]
    fn data_urls_are_not_links() {
        let clean = sanitize_composed(&format!("<a href=\"{}\">x</a>", pixel_url()));
        assert_eq!(clean, "<a>x</a>");
    }

    #[test]
    fn span_styles_keep_only_text_styles() {
        let clean = sanitize_composed(
            "<p><span style=\"color: #C00000; font-size: 14pt; background: url(https://x.test/a)\">a</span>\
             <span style=\"color: rgb(0, 112, 192)\">b</span>\
             <span style=\"color: expression(alert(1)); font-size: 900px\">c</span>\
             <span style=\"font-family: Aptos; float: left\">d</span></p>",
        );
        assert_eq!(
            clean,
            "<p><span style=\"color: #c00000; font-size: 14pt\">a</span>\
             <span style=\"color: rgb(0, 112, 192)\">b</span><span>c</span><span style=\"font-family: Aptos\">d</span></p>"
        );
        assert!(!sanitize_composed("<p style=\"color:red\">x</p>").contains("style"));
    }

    /// The composer's default font (card ux-93) is written as the toolbar
    /// writes a font: on a `span`, with a font list of plain names. The
    /// "System font" list the composer sends under another default is one.
    #[test]
    fn the_default_font_of_the_composer_survives() {
        let html = "<p><span style=\"font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif; font-size: 12pt; color: #0070c0\">x</span></p>";
        assert_eq!(sanitize_composed(html), html);
    }

    #[test]
    fn plain_text_writes_the_picture_alt_text() {
        let html = format!(
            "<p><img src=\"{0}\" alt=\"Harbor Supplies\"><br>Minh<img src=\"{0}\"></p>",
            pixel_url()
        );
        assert_eq!(
            html_to_text(&sanitize_composed(&html)),
            "Harbor Supplies\nMinh"
        );
    }

    #[test]
    fn inline_images_become_cid_parts_once_each() {
        let body = sanitize_composed(&format!(
            "<p>Hi</p><p><img src=\"{0}\" alt=\"a\"> <img src=\"{0}\" alt=\"b\"></p>\
             <p>src=\"{0}\" as text</p>",
            pixel_url()
        ));
        let (html, parts) = inline_images(&body, "m1@example.test");
        assert_eq!(parts.len(), 1);
        let part = &parts[0];
        assert_eq!(part.content_id.as_deref(), Some("image1.m1@example.test"));
        assert_eq!(part.content_type, "image/png");
        assert_eq!(part.name, "image1.png");
        assert_eq!(&part.data[..4], b"\x89PNG");
        assert_eq!(
            html.matches("src=\"cid:image1.m1@example.test\"").count(),
            2
        );
        assert_eq!(
            html.matches("data:image").count(),
            1,
            "text is left alone: {html}"
        );
        // The same input gives the same message on every attempt.
        assert_eq!(inline_images(&body, "m1@example.test").0, html);
    }

    /// Card ux-94 (D93): a picture's size and alt text, set in the composer,
    /// survive the save and the send.
    #[test]
    fn picture_size_and_alt_text_survive_saving_and_sending() {
        let body = sanitize_composed(&format!(
            "<p><img src=\"{0}\" width=\"640\" height=\"360\" alt=\"The north wall\">\
             <img src=\"{0}\" width=\"320\" height=\"180\" alt=\"\"></p>",
            pixel_url()
        ));
        assert!(
            body.contains("width=\"640\"") && body.contains("height=\"360\""),
            "{body}"
        );
        assert!(body.contains("alt=\"The north wall\""), "{body}");
        // A decorative picture keeps its empty alt text.
        assert!(body.contains("alt=\"\""), "{body}");
        let (html, parts) = inline_images(&body, "m1@example.test");
        assert_eq!(parts.len(), 1);
        for kept in [
            "width=\"640\"",
            "height=\"360\"",
            "alt=\"The north wall\"",
            "width=\"320\"",
            "height=\"180\"",
            "alt=\"\"",
        ] {
            assert!(html.contains(kept), "lost {kept}: {html}");
        }
        assert_eq!(
            html.matches("src=\"cid:image1.m1@example.test\"").count(),
            2
        );
        // Saving again changes nothing.
        assert_eq!(sanitize_composed(&body), body);
    }

    #[test]
    fn picture_sizes_outside_what_the_editor_keeps_are_dropped() {
        let body = sanitize_composed(&format!(
            "<img src=\"{0}\" width=\"0\" height=\"2001\" alt=\"x\">\
             <img src=\"{0}\" width=\"50%\" height=\"-3\">\
             <img src=\"{0}\" width=\" 2000 \" height=\"1\">",
            pixel_url()
        ));
        assert!(!body.contains("width=\"0\""), "{body}");
        assert!(!body.contains("2001"), "{body}");
        assert!(!body.contains("50%") && !body.contains("-3"), "{body}");
        assert!(
            body.contains("width=\"2000\"") && body.contains("height=\"1\""),
            "{body}"
        );
        assert_eq!(body.matches("<img").count(), 3, "{body}");
    }

    #[test]
    fn a_body_without_pictures_is_unchanged() {
        let body = "<p>Hello <b>there</b></p>";
        let (html, parts) = inline_images(body, "m1@example.test");
        assert_eq!(html, body);
        assert!(parts.is_empty());
    }

    #[test]
    fn without_pictures_keeps_everything_else() {
        let html = sanitize_composed(&format!(
            "<p><img src=\"{}\" alt=\"a > b\"> <b>Alice</b></p>",
            pixel_url()
        ));
        assert_eq!(without_pictures(&html), "<p> <b>Alice</b></p>");
        assert_eq!(without_pictures("<p>x</p>"), "<p>x</p>");
    }
}
