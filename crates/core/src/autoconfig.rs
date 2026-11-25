//! Finding IMAP, POP3 and SMTP settings from an autoconfig file (card
//! p2-auto-01; "IMAP, POP3 and SMTP settings from autoconfig" in the
//! architecture document).
//!
//! The file format and the lookup addresses follow
//! `draft-ietf-mailmaint-autoconfig-07`; section numbers in comments are that
//! revision's. Everything here is portable: the files are fetched through the
//! shell's [`HttpClient`], the MX record through its [`Dns`], and the time
//! limit through its [`Clock`] (invariant 3). No credentials are ever sent:
//! the requests carry only the domain in their address.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use quick_xml::events::{BytesStart, Event};

use crate::shell::dns::{Dns, DnsError, MxRecord};
use crate::shell::http::{HttpClient, HttpError, HttpRequest};
use crate::shell::time::Clock;

/// Total time all autoconfig lookups may take together.
pub const BUDGET: Duration = Duration::from_secs(10);

/// A larger answer is not an autoconfig file (real files are a few KiB).
pub const MAX_FILE_BYTES: usize = 64 * 1024;

/// Redirects to another origin followed for one address. The shell follows
/// redirects within one origin itself (D12).
const MAX_REDIRECTS: usize = 4;

/// The protocol of a server in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Imap,
    Pop3,
    Smtp,
}

/// The `socketType` of a server (section 3.5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketType {
    /// `SSL`: TLS from the start.
    Tls,
    /// `STARTTLS`.
    StartTls,
    /// `plain`: no encryption. Never used.
    Plain,
    /// Missing or a value the draft does not define.
    Unknown,
}

/// One `incomingServer` or `outgoingServer`, as written in the file, with
/// the placeholders of section 3.6 replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEntry {
    /// The `type` attribute, lower case: `imap`, `pop3`, `smtp`, or another
    /// type nomailer ignores.
    pub kind: String,
    pub hostname: Option<String>,
    /// `None` when missing or not a port number.
    pub port: Option<u16>,
    pub socket: SocketType,
    /// Every `authentication` value, in the file's order.
    pub authentication: Vec<String>,
    pub username: Option<String>,
}

/// The servers of one file, in the file's order (the provider's preference,
/// section 3.3.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigFile {
    pub incoming: Vec<ServerEntry>,
    pub outgoing: Vec<ServerEntry>,
}

/// Why an answer is not a usable autoconfig file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    /// Not UTF-8, or not well-formed XML.
    NotXml,
    /// Well-formed, but without a `clientConfig` root element.
    NotAutoconfig,
}

/// The parts of an email address the placeholders stand for.
struct Address<'a> {
    full: &'a str,
    local: &'a str,
    domain: &'a str,
}

impl<'a> Address<'a> {
    fn of(email: &'a str) -> Self {
        let full = email.trim();
        let (local, domain) = full.rsplit_once('@').unwrap_or((full, ""));
        Self {
            full,
            local,
            domain,
        }
    }

    /// Section 3.6: `%EMAILADDRESS%`, `%EMAILLOCALPART%`, `%EMAILDOMAIN%`.
    fn fill(&self, text: &str) -> String {
        text.replace("%EMAILADDRESS%", self.full)
            .replace("%EMAILLOCALPART%", self.local)
            .replace("%EMAILDOMAIN%", self.domain)
    }
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

fn type_attribute(start: &BytesStart<'_>) -> Result<String, ParseError> {
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| ParseError::NotXml)?;
        if local(attribute.key.as_ref()) == "type" {
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|_| ParseError::NotXml)?;
            return Ok(value.trim().to_ascii_lowercase());
        }
    }
    Ok(String::new())
}

/// The predefined entities of XML 1.0 and character references.
fn entity(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "apos" => Some('\''),
        "quot" => Some('"'),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code).filter(|&c| c != '\0')
        }
    }
}

/// The server being read and the text of its current child element.
struct Open {
    outgoing: bool,
    entry: ServerEntry,
    child: Option<String>,
    text: String,
}

impl Open {
    fn finish_child(&mut self, address: &Address<'_>) {
        let Some(name) = self.child.take() else {
            return;
        };
        let value = self.text.trim().to_owned();
        self.text.clear();
        match name.as_str() {
            "hostname" if !value.is_empty() => self.entry.hostname = Some(address.fill(&value)),
            "port" => self.entry.port = value.parse().ok().filter(|&p| p != 0),
            "socketType" => {
                self.entry.socket = match value.to_ascii_uppercase().as_str() {
                    "SSL" => SocketType::Tls,
                    "STARTTLS" => SocketType::StartTls,
                    "PLAIN" => SocketType::Plain,
                    _ => SocketType::Unknown,
                };
            }
            "authentication" if !value.is_empty() => self.entry.authentication.push(value),
            "username" if !value.is_empty() => self.entry.username = Some(address.fill(&value)),
            _ => {}
        }
    }
}

/// Reads an autoconfig file (section 3). Servers outside
/// `clientConfig/emailProvider` and unknown elements are ignored.
///
/// # Errors
///
/// When the answer is too large, not well-formed XML, or has no
/// `clientConfig` root.
pub fn parse(body: &[u8], email: &str) -> Result<ConfigFile, ParseError> {
    if body.len() > MAX_FILE_BYTES {
        return Err(ParseError::TooLarge);
    }
    let text = std::str::from_utf8(body).map_err(|_| ParseError::NotXml)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let address = Address::of(email);
    let mut reader = quick_xml::Reader::from_str(text);
    // The element names from the root down, local names only.
    let mut path: Vec<String> = Vec::new();
    let mut seen_root = false;
    let mut open: Option<Open> = None;
    let mut file = ConfigFile::default();

    loop {
        let event = reader.read_event().map_err(|_| ParseError::NotXml)?;
        match event {
            Event::Start(start) => {
                let name = local(start.name().as_ref()).to_owned();
                if path.is_empty() {
                    if seen_root || name != "clientConfig" {
                        return Err(ParseError::NotAutoconfig);
                    }
                    seen_root = true;
                }
                let depth = path.len();
                if depth == 2
                    && path[1] == "emailProvider"
                    && (name == "incomingServer" || name == "outgoingServer")
                {
                    open = Some(Open {
                        outgoing: name == "outgoingServer",
                        entry: ServerEntry {
                            kind: type_attribute(&start)?,
                            hostname: None,
                            port: None,
                            socket: SocketType::Unknown,
                            authentication: Vec::new(),
                            username: None,
                        },
                        child: None,
                        text: String::new(),
                    });
                } else if depth == 3
                    && let Some(server) = open.as_mut()
                {
                    server.child = Some(name.clone());
                    server.text.clear();
                }
                path.push(name);
            }
            Event::Empty(start) => {
                if path.is_empty() {
                    let qname = start.name();
                    if seen_root || local(qname.as_ref()) != "clientConfig" {
                        return Err(ParseError::NotAutoconfig);
                    }
                    seen_root = true;
                }
            }
            Event::End(_) => {
                path.pop();
                match path.len() {
                    3 => {
                        if let Some(server) = open.as_mut() {
                            server.finish_child(&address);
                        }
                    }
                    2 => {
                        if let Some(server) = open.take() {
                            if server.outgoing {
                                file.outgoing.push(server.entry);
                            } else {
                                file.incoming.push(server.entry);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(text) => {
                if path.len() == 4
                    && let Some(server) = open.as_mut()
                {
                    server.text.push_str(&text.xml10_content());
                }
            }
            Event::CData(data) => {
                if path.len() == 4
                    && let Some(server) = open.as_mut()
                {
                    server.text.push_str(&data.into_inner());
                }
            }
            Event::GeneralRef(reference) => {
                let c = entity(&reference).ok_or(ParseError::NotXml)?;
                if path.len() == 4
                    && let Some(server) = open.as_mut()
                {
                    server.text.push(c);
                }
            }
            Event::Eof if path.is_empty() => break,
            Event::Eof => return Err(ParseError::NotXml),
            _ => {}
        }
    }
    if seen_root {
        Ok(file)
    } else {
        Err(ParseError::NotAutoconfig)
    }
}

/// How the connection to a chosen server is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Tls,
    StartTls,
}

/// A server nomailer can connect to with a password, over TLS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// The servers chosen from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// IMAP or POP3.
    pub incoming: Server,
    pub outgoing: Server,
    /// The user name for both servers: the incoming server's `username`, or
    /// the email address when the file names none.
    pub username: String,
}

/// Lower-cases and validates a host name (letters, digits, hyphens, dots).
fn host_name(name: &str) -> Option<String> {
    let name = name.trim().trim_end_matches('.').to_ascii_lowercase();
    let valid = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    valid.then_some(name)
}

/// The domain of an email address, lower case, if it is a plain ASCII host
/// name with at least two labels.
#[must_use]
pub fn email_domain(email: &str) -> Option<String> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    if local.is_empty() {
        return None;
    }
    host_name(domain).filter(|d| d.contains('.'))
}

/// Password methods nomailer has (section 3.5.4). `password-cleartext` is
/// safe here because only encrypted connections are used.
fn password_auth(entry: &ServerEntry) -> bool {
    entry.authentication.is_empty()
        || entry.authentication.iter().any(|a| {
            a.eq_ignore_ascii_case("password-cleartext")
                || a.eq_ignore_ascii_case("password-encrypted")
        })
}

fn default_port(protocol: Protocol, security: Security) -> u16 {
    match (protocol, security) {
        (Protocol::Imap, Security::Tls) => 993,
        (Protocol::Imap, Security::StartTls) => 143,
        (Protocol::Pop3, Security::Tls) => 995,
        (Protocol::Pop3, Security::StartTls) => 110,
        (Protocol::Smtp, Security::Tls) => 465,
        (Protocol::Smtp, Security::StartTls) => 587,
    }
}

/// The entry as a usable server, or `None` if it is not one.
fn usable(entry: &ServerEntry, protocol: Protocol) -> Option<Server> {
    let wanted = match protocol {
        Protocol::Imap => "imap",
        Protocol::Pop3 => "pop3",
        Protocol::Smtp => "smtp",
    };
    if entry.kind != wanted || !password_auth(entry) {
        return None;
    }
    let security = match entry.socket {
        SocketType::Tls => Security::Tls,
        SocketType::StartTls => Security::StartTls,
        SocketType::Plain | SocketType::Unknown => return None,
    };
    Some(Server {
        protocol,
        host: host_name(entry.hostname.as_deref()?)?,
        port: entry
            .port
            .unwrap_or_else(|| default_port(protocol, security)),
        security,
    })
}

/// The best usable entry of one protocol: implicit TLS before STARTTLS,
/// then the file's order.
fn best(entries: &[ServerEntry], protocol: Protocol) -> Option<(Server, &ServerEntry)> {
    let found: Vec<(Server, &ServerEntry)> = entries
        .iter()
        .filter_map(|e| usable(e, protocol).map(|s| (s, e)))
        .collect();
    let tls = found.iter().position(|(s, _)| s.security == Security::Tls);
    let pick = tls.unwrap_or(0);
    found.into_iter().nth(pick)
}

/// Why a well-formed file gave no settings.
pub const NO_INCOMING: &str =
    "offers no IMAP or POP3 server that nomailer can use (encrypted, with a password)";
/// Why a well-formed file gave no settings.
pub const NO_OUTGOING: &str =
    "offers no SMTP server that nomailer can use (encrypted, with a password)";

/// Chooses the servers of a file: IMAP before POP3, implicit TLS before
/// STARTTLS, then the provider's order; servers without encryption or
/// without a password method are never chosen.
///
/// # Errors
///
/// Says in words why the file offers nothing usable.
pub fn choose(file: &ConfigFile, email: &str) -> Result<Settings, &'static str> {
    let (incoming, entry) = best(&file.incoming, Protocol::Imap)
        .or_else(|| best(&file.incoming, Protocol::Pop3))
        .ok_or(NO_INCOMING)?;
    let (outgoing, _) = best(&file.outgoing, Protocol::Smtp).ok_or(NO_OUTGOING)?;
    let username = entry
        .username
        .clone()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| email.trim().to_owned());
    Ok(Settings {
        incoming,
        outgoing,
        username,
    })
}

/// Which file the settings came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// A file on the email domain (section 4.1).
    Domain,
    /// A file on the domain of the email domain's MX host (section 4.3).
    MxDomain,
}

impl Via {
    /// A short phrase for the user: "found through …".
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::Domain => "your email domain's autoconfig file",
            Self::MxDomain => "the autoconfig file of your mail provider's domain",
        }
    }
}

/// One address tried, and what came of it. Never contains credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub url: String,
    pub result: String,
}

/// The outcome of a lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discovery {
    Found {
        settings: Settings,
        /// The address the file was asked for.
        url: String,
        via: Via,
        tried: Vec<Attempt>,
    },
    NotFound {
        tried: Vec<Attempt>,
    },
}

/// The addresses asked on a domain, in priority order: section 4.1 URLs 1.1
/// to 1.3, or for an MX domain section 4.3 URLs 3.1 and 3.3. Plain HTTP
/// (URL 1.4) is never asked, and the optional `emailaddress` parameter is
/// never sent.
#[must_use]
pub fn urls(domain: &str, via: Via) -> Vec<String> {
    let mut list = vec![
        format!("https://autoconfig.{domain}/.well-known/client-autoconfig.xml"),
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
    ];
    if via == Via::Domain {
        list.push(format!(
            "https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"
        ));
    }
    list
}

/// Section 4.3: the highest-priority MX host with its first label removed
/// (`%MXFULLDOMAIN%`), if that leaves a name of two labels or more that is
/// not the email domain itself.
#[must_use]
pub fn mx_domain(records: &[MxRecord], email_domain: &str) -> Option<String> {
    let best = records
        .iter()
        .filter(|r| !r.exchange.is_empty() && r.exchange != ".")
        .min_by_key(|r| r.preference)?;
    let host = host_name(&best.exchange)?;
    let (_, rest) = host.split_once('.')?;
    (rest.contains('.') && rest != email_domain).then(|| rest.to_owned())
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Asks one address for a file, without credentials, and chooses its
/// servers.
///
/// # Errors
///
/// Says in words why the address gave no settings.
pub async fn fetch<H: HttpClient>(http: &H, start: &str, email: &str) -> Result<Settings, String> {
    let mut url = start.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let response = http
            .send(HttpRequest {
                method: "GET".into(),
                url: url.clone(),
                headers: vec![("Accept".into(), "application/xml, text/xml".into())],
                body: Vec::new(),
                max_body: Some(MAX_FILE_BYTES),
            })
            .await
            .map_err(|e| match e {
                HttpError::Network(detail) => format!("no connection ({detail})"),
                HttpError::Timeout => "no answer in time".to_owned(),
            })?;
        match response.status {
            301 | 302 | 303 | 307 | 308 => {
                let target = header(&response.headers, "location")
                    .map(str::trim)
                    .ok_or("redirect without an address")?;
                if !target
                    .get(..8)
                    .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                {
                    return Err("redirected to an address that is not https".into());
                }
                url = target.to_owned();
            }
            200 => {
                let file = parse(&response.body, email).map_err(|e| match e {
                    ParseError::TooLarge => "the answer is too large for an autoconfig file",
                    ParseError::NotXml | ParseError::NotAutoconfig => "not an autoconfig file",
                })?;
                return choose(&file, email).map_err(str::to_owned);
            }
            status => return Err(format!("no autoconfig file (HTTP {status})")),
        }
    }
    Err("too many redirects".into())
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// The shared time limit of one lookup run.
struct Deadline<'a> {
    timer: Option<Boxed<'a, ()>>,
}

impl Deadline<'_> {
    fn passed(&mut self, cx: &mut std::task::Context<'_>) -> bool {
        match self.timer.as_mut() {
            None => true,
            Some(timer) => {
                if timer.as_mut().poll(cx).is_ready() {
                    self.timer = None;
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// Asks every address at the same time and returns the highest-ranked one
/// that gave settings: a lower-ranked answer wins only once every address
/// above it has failed, or the deadline has passed for it. Every address
/// passed over is added to `tried`.
async fn ranked<H: HttpClient>(
    http: &H,
    urls: Vec<String>,
    email: &str,
    deadline: &mut Deadline<'_>,
    tried: &mut Vec<Attempt>,
) -> Option<(String, Settings)> {
    struct Slot<'a> {
        url: String,
        probe: Option<Boxed<'a, Result<Settings, String>>>,
        outcome: Option<Result<Settings, String>>,
    }
    let mut slots: Vec<Slot<'_>> = urls
        .into_iter()
        .map(|url| {
            let start = url.clone();
            Slot {
                url,
                probe: Some(Box::pin(async move { fetch(http, &start, email).await })),
                outcome: None,
            }
        })
        .collect();
    let winner = poll_fn(|cx| {
        let late = deadline.passed(cx);
        for slot in &mut slots {
            if let Some(probe) = slot.probe.as_mut()
                && let Poll::Ready(result) = probe.as_mut().poll(cx)
            {
                slot.outcome = Some(result);
                slot.probe = None;
            }
        }
        for (i, slot) in slots.iter().enumerate() {
            match &slot.outcome {
                Some(Ok(_)) => return Poll::Ready(Some(i)),
                Some(Err(_)) => {}
                None if late => {}
                None => return Poll::Pending,
            }
        }
        Poll::Ready(None)
    })
    .await;
    let mut found = None;
    for (i, slot) in slots.into_iter().enumerate() {
        match (winner, slot.outcome) {
            (Some(w), Some(Ok(settings))) if w == i => {
                found = Some((slot.url, settings));
                break;
            }
            (_, Some(Err(result))) => tried.push(Attempt {
                url: slot.url,
                result,
            }),
            (_, _) => tried.push(Attempt {
                url: slot.url,
                result: "no answer in time".into(),
            }),
        }
    }
    found
}

/// Looks up the MX records of `domain`, or `None` once the deadline passes.
async fn mx_lookup<D: Dns>(
    dns: &D,
    domain: &str,
    deadline: &mut Deadline<'_>,
) -> Option<Result<Vec<MxRecord>, DnsError>> {
    let mut lookup = Box::pin(dns.mx(domain));
    poll_fn(|cx| {
        if let Poll::Ready(result) = lookup.as_mut().poll(cx) {
            return Poll::Ready(Some(result));
        }
        if deadline.passed(cx) {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

/// Finds IMAP or POP3 and SMTP settings for `email` from autoconfig files:
/// first the email domain's own, then those on its MX host's domain, all
/// within [`BUDGET`]. Returns `None` when the address has no usable domain.
pub async fn discover<H: HttpClient, D: Dns, C: Clock>(
    http: &H,
    dns: &D,
    clock: &C,
    email: &str,
) -> Option<Discovery> {
    let domain = email_domain(email)?;
    let mut deadline = Deadline {
        timer: Some(Box::pin(clock.sleep(BUDGET))),
    };
    let mut tried = Vec::new();
    if let Some((url, settings)) = ranked(
        http,
        urls(&domain, Via::Domain),
        email,
        &mut deadline,
        &mut tried,
    )
    .await
    {
        return Some(Discovery::Found {
            settings,
            url,
            via: Via::Domain,
            tried,
        });
    }
    let mx_name = format!("MX {domain}");
    let mx = match mx_lookup(dns, &domain, &mut deadline).await {
        None => {
            tried.push(Attempt {
                url: mx_name,
                result: "no answer in time".into(),
            });
            None
        }
        Some(Err(DnsError::NotFound)) => {
            tried.push(Attempt {
                url: mx_name,
                result: "no MX record".into(),
            });
            None
        }
        Some(Err(DnsError::Failed(detail))) => {
            tried.push(Attempt {
                url: mx_name,
                result: format!("lookup failed ({detail})"),
            });
            None
        }
        Some(Ok(records)) => mx_domain(&records, &domain),
    };
    if let Some(mx) = mx
        && let Some((url, settings)) = ranked(
            http,
            urls(&mx, Via::MxDomain),
            email,
            &mut deadline,
            &mut tried,
        )
        .await
    {
        return Some(Discovery::Found {
            settings,
            url,
            via: Via::MxDomain,
            tried,
        });
    }
    Some(Discovery::NotFound { tried })
}

#[cfg(test)]
#[path = "autoconfig_tests.rs"]
mod tests;
