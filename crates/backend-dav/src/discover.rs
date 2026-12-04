//! Finding a CalDAV and CardDAV server from an address (RFC 6764), and
//! signing in to find the user's homes (D83, "Discovery").
//!
//! [`find`] sends no credentials: it asks DNS for SRV records and probes
//! `/.well-known/` without `Authorization`. The UI shows the host it reached
//! (the context host); only after the user confirms does [`sign_in`] send
//! the password, by Basic authentication over `https:`, to that host and
//! hosts under its parent domain.

use nomailer_core::backend::mail::MailError;
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::dns::{Dns, DnsError};

use crate::address::{DavAddress, Scheduling, Via};
use crate::request::{self, Auth, Req, code};
use crate::url::{Url, host_allowed};
use crate::xml::{self, CALDAV, CARDDAV, DAV};

/// The most a discovery answer may be.
const MAX_SMALL: usize = 1024 * 1024;

/// Calendars or contacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Calendars,
    Contacts,
}

impl Group {
    fn service(self) -> &'static str {
        match self {
            Self::Calendars => "caldav",
            Self::Contacts => "carddav",
        }
    }
}

/// Where a group's server answers before sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The context path (the `.well-known` URL, or where it redirected to).
    pub url: Url,
    pub via: Via,
}

/// A place discovery asked, for "Where NoMailer looked".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looked {
    /// The SRV records of a domain.
    Dns(String),
    /// A URL that was probed.
    Url(String),
}

/// What discovery found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    pub cal: Option<Context>,
    pub card: Option<Context>,
    /// Every place asked, in order, without repeats.
    pub looked: Vec<Looked>,
}

impl Found {
    /// Nothing was found for either group.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cal.is_none() && self.card.is_none()
    }

    /// The server is Google's, whose CalDAV and CardDAV need OAuth, which
    /// NoMailer does not offer (D83, out of scope).
    #[must_use]
    pub fn is_google(&self) -> bool {
        [&self.cal, &self.card].into_iter().flatten().any(|c| {
            let h = c.url.hostname();
            h == "google.com" || h.ends_with(".google.com") || h.ends_with(".googleusercontent.com")
        })
    }

    fn look(&mut self, l: Looked) {
        if !self.looked.contains(&l) {
            self.looked.push(l);
        }
    }
}

/// The domain of an address (after the last `@`), lower case.
#[must_use]
pub fn domain_of(address: &str) -> Option<String> {
    let (_, d) = address.trim().rsplit_once('@')?;
    let d = d.trim().trim_end_matches('.').to_ascii_lowercase();
    (!d.is_empty() && d.contains('.') && !d.contains(['/', ':', ' '])).then_some(d)
}

/// A server the user entered (Add account, "Enter a server URL…"): both
/// groups are looked for there.
///
/// # Errors
///
/// [`code::NOT_SECURE`] for `http:`, [`code::INVALID`] for anything that is
/// not an `https:` URL.
pub fn manual(url: &str) -> Result<Found, MailError> {
    let url = Url::parse(url)?;
    let ctx = Context {
        url: url.clone(),
        via: Via::Manual,
    };
    Ok(Found {
        cal: Some(ctx.clone()),
        card: Some(ctx),
        looked: vec![Looked::Url(url.as_string())],
    })
}

/// Probes a candidate without credentials: a DAV server answers a
/// `PROPFIND` with 207, or 401 when it wants a sign-in.
async fn probe<H: HttpClient>(http: &H, url: Url) -> Result<Option<Url>, MailError> {
    let got = request::send(
        http,
        Req {
            method: "PROPFIND",
            url,
            depth: Some("0"),
            body: xml::propfind(&["d:current-user-principal"]),
            auth: None,
            max_body: MAX_SMALL,
            content_type: None,
            headers: Vec::new(),
        },
    )
    .await;
    match got {
        Ok(got) if matches!(got.response.status, 207 | 401) => Ok(Some(got.url)),
        Ok(_) => Ok(None),
        // A redirect to `http:` or elsewhere unusable: not here.
        Err(MailError::Rejected(_) | MailError::Protocol(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

async fn candidates<D: Dns>(
    dns: &D,
    group: Group,
    domain: &str,
    mail_host: Option<&str>,
    found: &mut Found,
) -> Vec<(Url, Via)> {
    let mut out = Vec::new();
    found.look(Looked::Dns(domain.to_owned()));
    if let Ok(mut records) = dns
        .srv(&format!("_{}s._tcp.{domain}", group.service()))
        .await
        .map_err(|e: DnsError| e)
    {
        records.retain(|r| r.target != "." && !r.target.is_empty());
        records.sort_by(|a, b| a.priority.cmp(&b.priority).then(b.weight.cmp(&a.weight)));
        for r in records {
            let host = if r.port == 443 || r.port == 0 {
                r.target.clone()
            } else {
                format!("{}:{}", r.target, r.port)
            };
            if let Ok(u) = Url::parse(&format!("https://{host}/.well-known/{}", group.service())) {
                out.push((u, Via::Srv));
            }
        }
    }
    if let Ok(u) = Url::parse(&format!("https://{domain}/.well-known/{}", group.service())) {
        out.push((u, Via::WellKnown));
    }
    if let Some(h) = mail_host
        .map(str::trim)
        .filter(|h| !h.is_empty() && *h != domain)
        && let Ok(u) = Url::parse(&format!("https://{h}/.well-known/{}", group.service()))
    {
        out.push((u, Via::MailHost));
    }
    out
}

/// Looks for the servers of an address, without credentials. `mail_host`
/// is the mail account's server, when discovery starts from one.
///
/// # Errors
///
/// [`MailError::Network`] only when every candidate failed for the network.
pub async fn find<H: HttpClient, D: Dns>(
    http: &H,
    dns: &D,
    address: &str,
    mail_host: Option<&str>,
) -> Result<Found, MailError> {
    let domain = domain_of(address).ok_or_else(|| MailError::Rejected(code::INVALID.into()))?;
    let mut found = Found::default();
    let mut network: Option<MailError> = None;
    let mut reached = false;
    for group in [Group::Calendars, Group::Contacts] {
        for (url, via) in candidates(dns, group, &domain, mail_host, &mut found).await {
            found.look(Looked::Url(url.as_string()));
            match probe(http, url).await {
                Ok(Some(at)) => {
                    reached = true;
                    let ctx = Some(Context { url: at, via });
                    match group {
                        Group::Calendars => found.cal = ctx,
                        Group::Contacts => found.card = ctx,
                    }
                    break;
                }
                Ok(None) => reached = true,
                Err(e) => network = Some(e),
            }
        }
    }
    match network {
        Some(e) if !reached => Err(e),
        _ => Ok(found),
    }
}

/// Signs in at each context found and reads the user's homes. Credentials
/// go only to each context's host and hosts under its parent domain.
///
/// # Errors
///
/// [`MailError::Authentication`] when the password is refused,
/// [`code::OTHER_AUTH`] when the server offers no password sign-in,
/// [`code::OTHER_SITE`] when a home is on a host credentials may not go to,
/// [`code::NOTHING`] when neither group has a home; network errors.
pub async fn sign_in<H: HttpClient>(
    http: &H,
    found: &Found,
    address: &str,
    username: &str,
    password: &str,
) -> Result<DavAddress, MailError> {
    let mut cal = None;
    let mut card = None;
    let mut via = Via::Manual;
    for (group, ctx) in [
        (Group::Calendars, &found.cal),
        (Group::Contacts, &found.card),
    ] {
        let Some(ctx) = ctx else {
            continue;
        };
        let auth = Auth::basic(username, password, ctx.url.clone());
        if let Some(home) = home(http, &auth, group).await? {
            via = ctx.via;
            match group {
                Group::Calendars => cal = Some(home),
                Group::Contacts => card = Some(home),
            }
        }
    }
    if cal.is_none() && card.is_none() {
        return Err(MailError::Rejected(code::NOTHING.into()));
    }
    // One `OPTIONS` on the calendar home tells both whether the server
    // schedules and whether it creates calendars; the address-book home is
    // asked only when it is another resource (card ux-80).
    let (scheduling, create_cal, cal_options) = match &cal {
        Some(home) => {
            let auth = Auth::basic(username, password, home.clone());
            let opts = options(http, &auth, home).await;
            // Checked again by the first sync when it cannot be told now.
            let scheduling = match &opts {
                Ok(o) => match scheduling_with(http, &auth, home, o.as_ref()).await {
                    Ok(s) => s,
                    Err(MailError::Rejected(_)) => Scheduling::None,
                    Err(_) => Scheduling::Unknown,
                },
                Err(_) => Scheduling::Unknown,
            };
            let opts = opts.ok();
            let create = opts
                .as_ref()
                .map(|o| o.as_ref().is_some_and(Options::makes_calendars));
            (scheduling, create, opts)
        }
        None => (Scheduling::None, None, None),
    };
    let create_card = match &card {
        Some(home) if cal.as_ref() == Some(home) => cal_options
            .as_ref()
            .map(|o| o.as_ref().is_some_and(Options::makes_address_books)),
        Some(home) => {
            let auth = Auth::basic(username, password, home.clone());
            options(http, &auth, home)
                .await
                .ok()
                .map(|o| o.as_ref().is_some_and(Options::makes_address_books))
        }
        None => None,
    };
    Ok(DavAddress {
        cal,
        card,
        address: address.trim().to_owned(),
        via,
        scheduling,
        create_cal,
        create_card,
    })
}

/// What a resource's `OPTIONS` answer says (RFC 4918 section 10.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The compliance classes of the `DAV` header, in lower case.
    pub dav: Vec<String>,
    /// The methods of the `Allow` header, in upper case, when it has one.
    pub allow: Option<Vec<String>>,
}

impl Options {
    fn has_class(&self, class: &str) -> bool {
        self.dav.iter().any(|c| c == class)
    }

    fn allows(&self, method: &str) -> Option<bool> {
        self.allow.as_ref().map(|a| a.iter().any(|m| m == method))
    }

    /// The user may create calendars here: `Allow` names `MKCALENDAR`, or,
    /// without an `Allow` header, the server offers `calendar-access`
    /// (card ux-80).
    #[must_use]
    pub fn makes_calendars(&self) -> bool {
        self.allows("MKCALENDAR")
            .unwrap_or_else(|| self.has_class("calendar-access"))
    }

    /// The user may create address books here: the server offers
    /// `extended-mkcol` (RFC 5689 section 3), and `Allow`, when given,
    /// names `MKCOL` (card ux-80).
    #[must_use]
    pub fn makes_address_books(&self) -> bool {
        self.has_class("extended-mkcol") && self.allows("MKCOL").unwrap_or(true)
    }
}

/// A resource's `OPTIONS` answer; `None` when the server answered with
/// anything but a success.
///
/// # Errors
///
/// Network errors (also `5xx`) and a refused password.
pub async fn options<H: HttpClient>(
    http: &H,
    auth: &Auth,
    url: &Url,
) -> Result<Option<Options>, MailError> {
    let got = request::send(
        http,
        Req {
            method: "OPTIONS",
            url: url.clone(),
            depth: None,
            body: String::new(),
            auth: Some(auth),
            max_body: MAX_SMALL,
            content_type: None,
            headers: Vec::new(),
        },
    )
    .await?;
    if !(200..300).contains(&got.response.status) {
        return Ok(None);
    }
    let list = |name: &str| {
        request::header(&got.response, name).map(|v| {
            v.split(',')
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        })
    };
    Ok(Some(Options {
        dav: list("DAV")
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.to_ascii_lowercase())
            .collect(),
        allow: list("Allow").map(|a| a.into_iter().map(|m| m.to_ascii_uppercase()).collect()),
    }))
}

/// Whether the server of the calendar home `home` sends scheduling
/// messages (RFC 6638): the home's `DAV` header names
/// `calendar-auto-schedule` and the principal has a `schedule-outbox-URL`
/// on a host the credentials may go to. A server that answers neither is
/// taken as not scheduling.
///
/// # Errors
///
/// Network errors (also `5xx`, so a server that does not answer `OPTIONS`
/// is asked again later) and a refused password; a refusal or another
/// answer gives [`Scheduling::None`].
pub async fn scheduling<H: HttpClient>(
    http: &H,
    auth: &Auth,
    home: &Url,
) -> Result<Scheduling, MailError> {
    match check_scheduling(http, auth, home).await {
        Err(MailError::Rejected(_)) => Ok(Scheduling::None),
        other => other,
    }
}

async fn check_scheduling<H: HttpClient>(
    http: &H,
    auth: &Auth,
    home: &Url,
) -> Result<Scheduling, MailError> {
    let opts = options(http, auth, home).await?;
    scheduling_with(http, auth, home, opts.as_ref()).await
}

/// [`scheduling`] from an `OPTIONS` answer already read.
async fn scheduling_with<H: HttpClient>(
    http: &H,
    auth: &Auth,
    home: &Url,
    opts: Option<&Options>,
) -> Result<Scheduling, MailError> {
    let auto = opts.is_some_and(|o| o.has_class("calendar-auto-schedule"));
    if !auto {
        return Ok(Scheduling::None);
    }
    let Some((at, r)) = propfind0(http, auth, home.clone(), &["d:current-user-principal"]).await?
    else {
        return Ok(Scheduling::None);
    };
    let Some(principal) = r
        .prop(DAV, "current-user-principal")
        .and_then(|p| p.hrefs().into_iter().next())
        .map(|h| at.join(&h))
        .transpose()?
        .filter(|p| host_allowed(&auth.context, p))
    else {
        return Ok(Scheduling::None);
    };
    let Some((at, r)) = propfind0(http, auth, principal, &["c:schedule-outbox-URL"]).await? else {
        return Ok(Scheduling::None);
    };
    let outbox = r
        .prop(CALDAV, "schedule-outbox-URL")
        .and_then(|p| p.hrefs().into_iter().next())
        .map(|h| at.join(&h))
        .transpose()?
        .filter(|o| host_allowed(&auth.context, o));
    Ok(outbox.map_or(Scheduling::None, Scheduling::Server))
}

async fn propfind0<H: HttpClient>(
    http: &H,
    auth: &Auth,
    url: Url,
    props: &[&str],
) -> Result<Option<(Url, xml::Response)>, MailError> {
    let got = request::send(
        http,
        Req {
            method: "PROPFIND",
            url,
            depth: Some("0"),
            body: xml::propfind(props),
            auth: Some(auth),
            max_body: MAX_SMALL,
            content_type: None,
            headers: Vec::new(),
        },
    )
    .await?;
    match got.response.status {
        207 => {
            let m = xml::multistatus(&got.response.body)
                .map_err(|_| MailError::Protocol("the server's answer is not WebDAV".into()))?;
            Ok(m.responses.into_iter().next().map(|r| (got.url, r)))
        }
        403 => Err(MailError::Rejected(code::FORBIDDEN.into())),
        _ => Ok(None),
    }
}

/// The group's home: from the principal (RFC 5397), else from the context
/// itself.
async fn home<H: HttpClient>(
    http: &H,
    auth: &Auth,
    group: Group,
) -> Result<Option<Url>, MailError> {
    let (ns, set) = match group {
        Group::Calendars => (CALDAV, "calendar-home-set"),
        Group::Contacts => (CARDDAV, "addressbook-home-set"),
    };
    let props = [
        "d:current-user-principal",
        "c:calendar-home-set",
        "a:addressbook-home-set",
    ];
    let Some((at, ctx)) = propfind0(http, auth, auth.context.clone(), &props).await? else {
        return Ok(None);
    };
    let principal = ctx
        .prop(DAV, "current-user-principal")
        .and_then(|p| p.hrefs().into_iter().next())
        .map(|h| at.join(&h))
        .transpose()?;
    let from_principal = match &principal {
        Some(p) => {
            if !host_allowed(&auth.context, p) {
                return Err(MailError::Rejected(code::OTHER_SITE.into()));
            }
            propfind0(http, auth, p.clone(), &props).await?
        }
        None => None,
    };
    let (base, response) = from_principal.unwrap_or((at, ctx));
    let Some(href) = response
        .prop(ns, set)
        .and_then(|s| s.hrefs().into_iter().next())
    else {
        return Ok(None);
    };
    let home = base.join(&href)?;
    if !host_allowed(&auth.context, &home) {
        return Err(MailError::Rejected(code::OTHER_SITE.into()));
    }
    Ok(Some(home))
}
