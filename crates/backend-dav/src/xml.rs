//! The WebDAV XML this backend reads and writes: a namespace-aware tree of
//! a response, the `multistatus` of RFC 4918 section 14.16, and the request
//! bodies.

use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;

/// `DAV:` (RFC 4918).
pub const DAV: &str = "DAV:";
/// CalDAV (RFC 4791).
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
/// CardDAV (RFC 6352).
pub const CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";
/// Calendar Server extensions (`getctag`).
pub const CS: &str = "http://calendarserver.org/ns/";
/// Apple's iCal extensions (`calendar-color`).
pub const APPLE: &str = "http://apple.com/ns/ical/";

/// The body is not well-formed XML.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlError;

/// One element: namespace, local name, its text and its children.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Elem {
    pub ns: String,
    pub name: String,
    pub text: String,
    /// Attributes by local name (`name` of `<C:comp name="VEVENT"/>`).
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Elem>,
}

impl Elem {
    /// Whether this element is `{ns}name`.
    #[must_use]
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    /// The first child `{ns}name`.
    #[must_use]
    pub fn child(&self, ns: &str, name: &str) -> Option<&Elem> {
        self.children.iter().find(|c| c.is(ns, name))
    }

    /// Every child `{ns}name`.
    pub fn children_named<'a>(
        &'a self,
        ns: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Elem> {
        self.children.iter().filter(move |c| c.is(ns, name))
    }

    /// Whether some descendant, at any depth, is `{ns}name`.
    #[must_use]
    pub fn has(&self, ns: &str, name: &str) -> bool {
        self.children
            .iter()
            .any(|c| c.is(ns, name) || c.has(ns, name))
    }

    /// The text of each `DAV:href` child, trimmed.
    #[must_use]
    pub fn hrefs(&self) -> Vec<String> {
        self.children_named(DAV, "href")
            .map(|h| h.text.trim().to_owned())
            .filter(|h| !h.is_empty())
            .collect()
    }

    /// The attribute with this local name.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The text, trimmed.
    #[must_use]
    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let num = name.strip_prefix('#')?;
            let code = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

fn attributes(
    start: &quick_xml::events::BytesStart<'_>,
) -> Result<Vec<(String, String)>, XmlError> {
    let mut out = Vec::new();
    for a in start.attributes() {
        let a = a.map_err(|_| XmlError)?;
        let key = a.key.local_name().as_ref().to_owned();
        if key == "xmlns" || a.key.as_ref().starts_with("xmlns:") {
            continue;
        }
        let value = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|_| XmlError)?;
        out.push((key, value.into_owned()));
    }
    Ok(out)
}

/// Reads a document into the tree of its root element.
///
/// # Errors
///
/// [`XmlError`] when it is not well-formed.
pub fn parse(body: &[u8]) -> Result<Elem, XmlError> {
    let text = std::str::from_utf8(body).map_err(|_| XmlError)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = NsReader::from_str(text);
    let mut stack: Vec<Elem> = Vec::new();
    let mut root: Option<Elem> = None;
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(|_| XmlError)?;
        let ns = match ns {
            ResolveResult::Bound(n) => n.as_ref().to_owned(),
            _ => String::new(),
        };
        if root.is_some() && stack.is_empty() && matches!(event, Event::Start(_) | Event::Empty(_))
        {
            return Err(XmlError);
        }
        match event {
            Event::Start(e) => stack.push(Elem {
                ns,
                name: e.local_name().as_ref().to_owned(),
                attrs: attributes(&e)?,
                ..Elem::default()
            }),
            Event::Empty(e) => {
                let elem = Elem {
                    ns,
                    name: e.local_name().as_ref().to_owned(),
                    attrs: attributes(&e)?,
                    ..Elem::default()
                };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(elem),
                    None => root = Some(elem),
                }
            }
            Event::End(_) => {
                let elem = stack.pop().ok_or(XmlError)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(elem),
                    None => root = Some(elem),
                }
            }
            Event::Text(t) => {
                if let Some(e) = stack.last_mut() {
                    e.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(d) => {
                if let Some(e) = stack.last_mut() {
                    e.text.push_str(&d.into_inner());
                }
            }
            Event::GeneralRef(r) => {
                let name = r.as_ref().to_owned();
                let c = entity(&name).ok_or(XmlError)?;
                if let Some(e) = stack.last_mut() {
                    e.text.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(XmlError);
    }
    root.ok_or(XmlError)
}

/// The status code of a `DAV:status` text (`HTTP/1.1 404 Not Found`).
#[must_use]
pub fn status_code(text: &str) -> Option<u16> {
    text.split_whitespace().nth(1)?.parse().ok()
}

/// One `DAV:response` of a multistatus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub href: String,
    /// The response's own `DAV:status`, when it has one (no propstat).
    pub status: Option<u16>,
    /// The properties found (the contents of `prop` in 2xx propstats).
    pub props: Vec<Elem>,
}

impl Response {
    /// The found property `{ns}name`.
    #[must_use]
    pub fn prop(&self, ns: &str, name: &str) -> Option<&Elem> {
        self.props.iter().find(|p| p.is(ns, name))
    }
}

/// A multistatus: its responses and, for `sync-collection`, its new token.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Multistatus {
    pub responses: Vec<Response>,
    pub sync_token: Option<String>,
}

/// Reads a `DAV:multistatus`.
///
/// # Errors
///
/// [`XmlError`] when the body is not one.
pub fn multistatus(body: &[u8]) -> Result<Multistatus, XmlError> {
    let root = parse(body)?;
    if !root.is(DAV, "multistatus") {
        return Err(XmlError);
    }
    let mut out = Multistatus {
        sync_token: root
            .child(DAV, "sync-token")
            .map(|t| t.trimmed().to_owned())
            .filter(|t| !t.is_empty()),
        ..Multistatus::default()
    };
    for r in root.children_named(DAV, "response") {
        let Some(href) = r.hrefs().into_iter().next() else {
            continue;
        };
        let mut response = Response {
            href,
            status: r.child(DAV, "status").and_then(|s| status_code(&s.text)),
            props: Vec::new(),
        };
        for ps in r.children_named(DAV, "propstat") {
            let ok = ps
                .child(DAV, "status")
                .and_then(|s| status_code(&s.text))
                .is_some_and(|c| (200..300).contains(&c));
            if let (true, Some(prop)) = (ok, ps.child(DAV, "prop")) {
                response.props.extend(prop.children.iter().cloned());
            }
        }
        out.responses.push(response);
    }
    Ok(out)
}

/// Escapes text for an XML element.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

const HEAD: &str = r#"<?xml version="1.0" encoding="utf-8"?>"#;
const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/" xmlns:ap="http://apple.com/ns/ical/""#;

/// A `PROPFIND` for these properties (`d:`, `c:`, `a:`, `cs:` and `ap:`
/// prefixes).
#[must_use]
pub fn propfind(props: &[&str]) -> String {
    let inner: String = props.iter().map(|p| format!("<{p}/>")).collect();
    format!("{HEAD}<d:propfind {NS}><d:prop>{inner}</d:prop></d:propfind>")
}

/// A `sync-collection` report (RFC 6578) from `token` (empty for all).
#[must_use]
pub fn sync_collection(token: &str) -> String {
    format!(
        "{HEAD}<d:sync-collection {NS}><d:sync-token>{}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>",
        escape(token)
    )
}

/// A `calendar-multiget` or `addressbook-multiget` of `hrefs`.
#[must_use]
pub fn multiget(calendar: bool, hrefs: &[String]) -> String {
    let (root, data) = if calendar {
        ("c:calendar-multiget", "c:calendar-data")
    } else {
        ("a:addressbook-multiget", "a:address-data")
    };
    let hrefs: String = hrefs
        .iter()
        .map(|h| format!("<d:href>{}</d:href>", escape(h)))
        .collect();
    format!("{HEAD}<{root} {NS}><d:prop><d:getetag/><{data}/></d:prop>{hrefs}</{root}>")
}

/// A `calendar-query` or `addressbook-query` for objects whose `UID` is
/// `uid` (RFC 4791 section 9.7.5, RFC 6352 section 10.5). A calendar's
/// text match is a substring match; the caller checks the hits.
#[must_use]
pub fn uid_query(calendar: bool, uid: &str) -> String {
    let uid = escape(uid);
    if calendar {
        format!(
            r#"{HEAD}<c:calendar-query {NS}><d:prop><d:getetag/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:prop-filter name="UID"><c:text-match collation="i;octet">{uid}</c:text-match></c:prop-filter></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#
        )
    } else {
        format!(
            r#"{HEAD}<a:addressbook-query {NS}><d:prop><d:getetag/></d:prop><a:filter><a:prop-filter name="UID"><a:text-match collation="i;octet" match-type="equals">{uid}</a:text-match></a:prop-filter></a:filter></a:addressbook-query>"#
        )
    }
}

/// A `PROPPATCH` setting a calendar's Apple `calendar-color`.
#[must_use]
pub fn set_color(color: &str) -> String {
    format!(
        "{HEAD}<d:propertyupdate {NS}><d:set><d:prop><ap:calendar-color>{}</ap:calendar-color></d:prop></d:set></d:propertyupdate>",
        escape(color)
    )
}

/// The body of a `MKCALENDAR` (RFC 4791 section 5.3.1) for a calendar of
/// events, or of an extended `MKCOL` (RFC 5689) for an address book.
#[must_use]
pub fn make_collection(calendar: bool, name: &str) -> String {
    let name = escape(name);
    if calendar {
        format!(
            r#"{HEAD}<c:mkcalendar {NS}><d:set><d:prop><d:displayname>{name}</d:displayname><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set></d:prop></d:set></c:mkcalendar>"#
        )
    } else {
        format!(
            "{HEAD}<d:mkcol {NS}><d:set><d:prop><d:resourcetype><d:collection/><a:addressbook/></d:resourcetype><d:displayname>{name}</d:displayname></d:prop></d:set></d:mkcol>"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multistatus_with_default_namespaces_and_404_propstats() {
        let body = br#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/cal/u/</D:href><D:propstat><D:prop><calendar-color xmlns="http://apple.com/ns/ical/"/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat><D:propstat><D:prop><D:displayname>A &amp; B</D:displayname><C:getctag xmlns:C="http://calendarserver.org/ns/">&quot;7&quot;</C:getctag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:sync-token>t1</D:sync-token></D:multistatus>"#;
        let m = multistatus(body).unwrap();
        assert_eq!(m.sync_token.as_deref(), Some("t1"));
        let r = &m.responses[0];
        assert_eq!(r.href, "/dav/cal/u/");
        assert_eq!(r.prop(DAV, "displayname").unwrap().text, "A & B");
        assert_eq!(r.prop(CS, "getctag").unwrap().text, "\"7\"");
        assert!(r.prop(APPLE, "calendar-color").is_none());
        assert_eq!(multistatus(b"<x/>"), Err(XmlError));
        assert_eq!(multistatus(b"not xml <"), Err(XmlError));
    }

    #[test]
    fn requests_escape_hrefs() {
        let m = multiget(false, &["/a&b".to_owned()]);
        assert!(m.contains("<d:href>/a&amp;b</d:href>"));
        assert!(m.contains("a:addressbook-multiget"));
        assert!(propfind(&["d:displayname"]).contains("<d:prop><d:displayname/></d:prop>"));
    }
}
