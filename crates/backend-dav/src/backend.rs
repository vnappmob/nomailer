//! A DAV account as a Calendar and Contacts backend (D83, "The backend"
//! and "Writes through the operation queue").
//!
//! Server ids: a collection's id is its href and an object's id is its
//! href, as paths on the home's host (an absolute URL when the server puts
//! them elsewhere within the host rule). The sync state of each kind is a
//! [`State`]: a `sync-collection` token per collection when the collection
//! reports `DAV:sync-token`, else its `getctag` and the `getetag` of every
//! object.
//!
//! The generic PIM sync calls [`PimBackend::list_collections`] first; the
//! listing is kept for the object methods of the same sync.
//!
//! Writes (slice 2) are whole resources: an update reads the resource with
//! its `ETag`, applies the patch, writes it back merged with the text it
//! read (`pim::icalendar::write_event`) and `PUT`s it with `If-Match`; a
//! `412` repeats that twice before the queue retries later. A create
//! `PUT`s to a name made from the `uid` with `If-None-Match: *`, so a
//! create repeated after a lost answer finds its own object and becomes an
//! update. A move is `MOVE` (else a copy and a delete), which changes the
//! object's href: [`PimBackend::moved_id`] gives the new one.

use std::collections::{BTreeMap, HashMap};

use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
use nomailer_core::backend::pim::{
    ObjectChanges, ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind,
    RemoteCollection, RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::pim::icalendar::{self, Agent};
use nomailer_core::pim::{event, vcard};
use nomailer_core::shell::HttpClient;
use serde_json::{Map, Value};

use crate::address::{DavAddress, Scheduling};
use crate::request::{self, Auth, Req};
use crate::state::{Collection, State};
use crate::url::{Url, host_allowed, same_path};
use crate::xml::{self, APPLE, CALDAV, CARDDAV, CS, DAV, Multistatus};

/// The most one event or card may be; larger ones are skipped.
pub const MAX_OBJECT: usize = 1024 * 1024;
/// The most objects read from one collection; the rest are skipped.
pub const MAX_PER_COLLECTION: usize = 20_000;
/// Objects asked for in one multiget.
const MULTIGET: usize = 100;
/// The most a listing or multiget answer may be.
const MAX_LISTING: usize = 64 * 1024 * 1024;
/// `sync-collection` rounds of one collection in one call before the rest
/// is left for the next call.
const MAX_ROUNDS: usize = 50;
/// Reads and writes of one update after a `412` before the queue retries.
const WRITE_TRIES: usize = 3;

/// What was left out of a sync, for the status line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Calendar objects that hold no event (tasks, journal entries).
    pub not_events: usize,
    /// Objects past [`MAX_OBJECT`] or that could not be read.
    pub unreadable: usize,
    /// Objects past [`MAX_PER_COLLECTION`].
    pub over_limit: usize,
}

#[derive(Debug, Clone)]
struct Listed {
    url: Url,
    id: String,
    sync_token: Option<String>,
    ctag: Option<String>,
}

/// A DAV account's calendars and address books.
pub struct DavAccount<H> {
    http: H,
    address: DavAddress,
    username: String,
    password: String,
    now_ms: i64,
    listed: HashMap<PimKind, Vec<Listed>>,
    /// The listing of a full sync, for `list_objects`.
    full: HashMap<PimKind, Vec<RemoteObjectId>>,
    /// The collection of each object seen in this sync.
    owner: HashMap<String, String>,
    /// The new href of each object an update moved.
    moved: HashMap<String, String>,
    skipped: Skipped,
}

/// What a `PUT` did.
enum Put {
    Done {
        location: Option<String>,
    },
    /// `412`: the condition failed (changed meanwhile, or exists).
    Precondition,
    /// The resource or its collection is gone.
    Gone,
}

/// What an update found.
enum Updated {
    Done,
    Gone,
}

fn media(kind: PimKind) -> &'static str {
    match kind {
        PimKind::Calendar => "text/calendar; charset=utf-8",
        PimKind::Contacts => "text/vcard; charset=utf-8",
    }
}

/// The resource name of a new object: its `uid` when that is letters,
/// digits and `-` only, otherwise a hash of it (D83, "Create").
#[must_use]
pub fn object_name(kind: PimKind, uid: &str) -> String {
    let ext = match kind {
        PimKind::Calendar => "ics",
        PimKind::Contacts => "vcf",
    };
    let plain = !uid.is_empty()
        && uid.len() <= 120
        && uid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if plain {
        format!("{uid}.{ext}")
    } else {
        // FNV-1a, 64 bits: stable across runs and platforms.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in uid.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("nomailer-{h:016x}.{ext}")
    }
}

/// `YYYYMMDDTHHMMSSZ` for milliseconds since the Unix epoch.
fn stamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The collection part of an object's url (up to its last `/`).
fn parent_of(url: &Url) -> Result<Url, MailError> {
    let path = url.path();
    let cut = path.trim_end_matches('/').rfind('/').unwrap_or(0);
    Ok(url.join(&path[..=cut])?)
}

/// The last segment of an object's url.
fn name_of(url: &Url) -> String {
    url.path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// A refused write, by status.
fn refused(status: u16) -> MailError {
    MailError::Rejected(
        match status {
            403 => "forbidden",
            413 => "tooLarge",
            507 => "noRoom",
            _ => "invalidProperties",
        }
        .into(),
    )
}

fn kind_home(address: &DavAddress, kind: PimKind) -> Option<&Url> {
    match kind {
        PimKind::Calendar => address.cal.as_ref(),
        PimKind::Contacts => address.card.as_ref(),
    }
}

fn protocol(_: xml::XmlError) -> MailError {
    MailError::Protocol("the server's answer is not WebDAV".into())
}

impl<H: HttpClient> DavAccount<H> {
    /// An account at `address`, signing in with these credentials. `now_ms`
    /// is the time of this sync, for the daily full listing.
    pub fn new(http: H, address: DavAddress, username: &str, password: &str, now_ms: i64) -> Self {
        Self {
            http,
            address,
            username: username.to_owned(),
            password: password.to_owned(),
            now_ms,
            listed: HashMap::new(),
            full: HashMap::new(),
            owner: HashMap::new(),
            moved: HashMap::new(),
            skipped: Skipped::default(),
        }
    }

    /// The account's address, with what the last calendar listing learned
    /// about scheduling: the shell stores it when it differs from the
    /// stored one (an account added before slice 4).
    #[must_use]
    pub fn address(&self) -> &DavAddress {
        &self.address
    }

    /// Whether the server sends the scheduling messages of the user's
    /// writes (D83, "Scheduling").
    fn server_schedules(&self) -> bool {
        matches!(self.address.scheduling, Scheduling::Server(_))
    }

    /// Who sends the messages of a calendar write: the server when the user
    /// asked to send and it can, else nobody.
    fn agent(&self, notify: bool) -> Agent {
        if notify && self.server_schedules() {
            Agent::Server
        } else {
            Agent::Client
        }
    }

    /// Whether `body` is the user's copy of a meeting someone else
    /// organizes, whose scheduling parameters are the server's to keep:
    /// the organizer is another address and the account's own address is
    /// among the people invited. A meeting the user organizes from another
    /// of their addresses (an alias of the paired mail account) does not
    /// list the account's address, so it stays the user's to mark.
    fn someone_elses(&self, body: &Map<String, Value>) -> bool {
        let me = &self.address.address;
        let view = event::view(body);
        view.organizer
            .as_deref()
            .is_some_and(|o| !o.eq_ignore_ascii_case(me))
            && view.participants.iter().any(|p| {
                p.email
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(me))
            })
    }

    /// What this backend left out since it was made.
    #[must_use]
    pub fn skipped(&self) -> Skipped {
        self.skipped
    }

    /// Credentials for the kind's home: they were confirmed for it.
    /// Whether the server lets the user create collections of `kind`, when
    /// not known yet: asked with `OPTIONS` on the home when a listing finds
    /// none, the one time the answer matters (card ux-80). A failure leaves
    /// it unknown, for the next empty listing to ask again.
    async fn learn_creating(&mut self, kind: PimKind, home: &Url) {
        let known = match kind {
            PimKind::Calendar => self.address.create_cal,
            PimKind::Contacts => self.address.create_card,
        };
        if known.is_some() {
            return;
        }
        let Ok(auth) = self.auth_for(kind) else {
            return;
        };
        let Ok(opts) = crate::discover::options(&self.http, &auth, home).await else {
            return;
        };
        match kind {
            PimKind::Calendar => {
                self.address.create_cal = Some(
                    opts.as_ref()
                        .is_some_and(crate::discover::Options::makes_calendars),
                );
            }
            PimKind::Contacts => {
                self.address.create_card = Some(
                    opts.as_ref()
                        .is_some_and(crate::discover::Options::makes_address_books),
                );
            }
        }
    }

    /// Sends `MKCALENDAR` or extended `MKCOL` for a collection named `name`
    /// at `segment` under the kind's home; returns the answer's status.
    async fn make_at(
        &self,
        kind: PimKind,
        home: &Url,
        segment: &str,
        name: &str,
    ) -> Result<(Url, u16), MailError> {
        let calendar = kind == PimKind::Calendar;
        let url = home.join(segment)?;
        let (status, _, _) = self
            .send_raw(
                kind,
                if calendar { "MKCALENDAR" } else { "MKCOL" },
                url.clone(),
                xml::make_collection(calendar, name),
                None,
                Vec::new(),
            )
            .await?;
        Ok((url, status))
    }

    /// Whether a collection of `kind` exists at `url`.
    async fn collection_at(&self, kind: PimKind, url: &Url) -> Result<bool, MailError> {
        let auth = self.auth_for(kind)?;
        let got = request::send(
            &self.http,
            Req {
                method: "PROPFIND",
                url: url.clone(),
                depth: Some("0"),
                body: xml::propfind(&["d:resourcetype"]),
                auth: Some(&auth),
                max_body: MAX_LISTING,
                content_type: None,
                headers: Vec::new(),
            },
        )
        .await?;
        if got.response.status != 207 {
            return Ok(false);
        }
        let m = xml::multistatus(&got.response.body).map_err(protocol)?;
        Ok(m.responses.iter().any(|r| {
            r.status.is_none_or(|s| s == 200)
                && r.prop(DAV, "resourcetype").is_some_and(|t| match kind {
                    PimKind::Calendar => t.has(CALDAV, "calendar"),
                    PimKind::Contacts => t.has(CARDDAV, "addressbook"),
                })
        }))
    }

    fn auth_for(&self, kind: PimKind) -> Result<Auth, MailError> {
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?;
        Ok(Auth::basic(&self.username, &self.password, home.clone()))
    }

    fn id_of(home: &Url, url: &Url) -> String {
        if url.host() == home.host() {
            url.path().to_owned()
        } else {
            url.as_string()
        }
    }

    async fn report(
        &self,
        kind: PimKind,
        method: &str,
        url: Url,
        depth: &str,
        body: String,
    ) -> Result<(u16, Url, Vec<u8>), MailError> {
        let auth = self.auth_for(kind)?;
        let got = request::send(
            &self.http,
            Req {
                method,
                url,
                depth: Some(depth),
                body,
                auth: Some(&auth),
                max_body: MAX_LISTING,
                content_type: None,
                headers: Vec::new(),
            },
        )
        .await?;
        Ok((got.response.status, got.url, got.response.body))
    }

    /// Sends a request with a body of `content_type` and these headers;
    /// returns the status, the response's headers and its body.
    async fn send_raw(
        &self,
        kind: PimKind,
        method: &str,
        url: Url,
        body: String,
        content_type: Option<&str>,
        headers: Vec<(&'static str, String)>,
    ) -> Result<(u16, Vec<(String, String)>, Vec<u8>), MailError> {
        let auth = self.auth_for(kind)?;
        let got = request::send(
            &self.http,
            Req {
                method,
                url,
                depth: None,
                body,
                auth: Some(&auth),
                max_body: MAX_OBJECT * 2,
                content_type,
                headers,
            },
        )
        .await?;
        Ok((got.response.status, got.response.headers, got.response.body))
    }

    /// The resource's text and `ETag`, or `None` when it is gone.
    async fn fetch(
        &self,
        kind: PimKind,
        url: &Url,
    ) -> Result<Option<(String, Option<String>)>, MailError> {
        let (status, headers, body) = self
            .send_raw(kind, "GET", url.clone(), String::new(), None, Vec::new())
            .await?;
        match status {
            200 => {
                let etag = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("ETag"))
                    .map(|(_, v)| v.clone());
                Ok(Some((String::from_utf8_lossy(&body).into_owned(), etag)))
            }
            404 | 410 => Ok(None),
            403 => Err(MailError::Rejected("forbidden".into())),
            other => Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }

    /// Writes an object's text: a create (`If-None-Match: *`) or an update
    /// (`If-Match` with the `ETag` read, when the server gave one).
    async fn put(
        &self,
        kind: PimKind,
        url: &Url,
        text: String,
        etag: Option<&str>,
        create: bool,
    ) -> Result<Put, MailError> {
        let mut headers = Vec::new();
        if create {
            headers.push(("If-None-Match", "*".to_owned()));
        } else if let Some(e) = etag {
            headers.push(("If-Match", e.to_owned()));
        }
        let (status, got, _) = self
            .send_raw(kind, "PUT", url.clone(), text, Some(media(kind)), headers)
            .await?;
        match status {
            200..=299 => Ok(Put::Done {
                location: got
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("Location"))
                    .map(|(_, v)| v.clone()),
            }),
            412 => Ok(Put::Precondition),
            404 | 409 | 410 => Ok(Put::Gone),
            400 | 403 | 413 | 415 | 422 | 507 => Err(refused(status)),
            other => Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }

    /// An object's text: the body written for its kind, merged with the
    /// text the server held for an update.
    fn encode(
        &self,
        kind: PimKind,
        body: &Map<String, Value>,
        old: Option<&str>,
        patched: &[String],
        agent: Agent,
    ) -> Result<String, MailError> {
        match kind {
            PimKind::Calendar => {
                let agent = if self.someone_elses(body) {
                    Agent::Keep
                } else {
                    agent
                };
                icalendar::write_event_as(body, old, patched, &stamp(self.now_ms), agent)
                    .map_err(|_| MailError::Rejected("invalidProperties".into()))
            }
            PimKind::Contacts => {
                let mut card = body.clone();
                card.remove("id");
                card.remove("addressBookIds");
                Ok(vcard::write(&card))
            }
        }
    }

    /// Reads the object at `url`, applies `patch` and writes it back with
    /// `If-Match`, up to [`WRITE_TRIES`] times while it changes meanwhile.
    async fn write_update(
        &mut self,
        kind: PimKind,
        url: &Url,
        patch: &Map<String, Value>,
        agent: Agent,
    ) -> Result<Updated, MailError> {
        let patched: Vec<String> = patch.keys().cloned().collect();
        for _ in 0..WRITE_TRIES {
            let Some((text, etag)) = self.fetch(kind, url).await? else {
                return Ok(Updated::Gone);
            };
            let old = match kind {
                PimKind::Calendar => icalendar::read_event(text.as_bytes()).ok(),
                PimKind::Contacts => vcard::read(&text).ok(),
            }
            .ok_or_else(|| MailError::Protocol("the server's copy cannot be read".into()))?;
            let merged = nomailer_core::pim::apply_patch(Some(&old), patch);
            let out = self.encode(kind, &merged, Some(&text), &patched, agent)?;
            match self.put(kind, url, out, etag.as_deref(), false).await? {
                Put::Done { .. } => return Ok(Updated::Done),
                Put::Gone => return Ok(Updated::Gone),
                Put::Precondition => {}
            }
        }
        Err(MailError::Network(
            "the item kept changing on the server".into(),
        ))
    }

    /// Moves an object into `target` (a collection url) and returns its new
    /// url: `MOVE`, else a copy and a delete of the original.
    async fn move_to(&mut self, kind: PimKind, url: &Url, target: &Url) -> Result<Url, MailError> {
        let dest = target.join(&name_of(url))?;
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?;
        if !host_allowed(home, &dest) {
            return Err(MailError::Rejected(request::code::OTHER_SITE.into()));
        }
        let (status, _, _) = self
            .send_raw(
                kind,
                "MOVE",
                url.clone(),
                String::new(),
                None,
                vec![
                    ("Destination", dest.as_string()),
                    ("Overwrite", "F".to_owned()),
                ],
            )
            .await?;
        match status {
            200..=299 => return Ok(dest),
            // An earlier move whose answer was lost.
            404 | 410 if self.fetch(kind, &dest).await?.is_some() => return Ok(dest),
            404 | 410 => return Err(MailError::NotFound),
            // Refused, another host, or the name is taken: copy instead.
            403 | 405 | 412 | 501 | 502 => {}
            other => return Err(MailError::Protocol(format!("the server answered {other}"))),
        }
        let Some((text, _)) = self.fetch(kind, url).await? else {
            return Err(MailError::NotFound);
        };
        let mut dest = dest;
        match self.put(kind, &dest, text.clone(), None, true).await? {
            Put::Done { location } => {
                if let Some(l) = location {
                    dest = dest.join(&l)?;
                }
            }
            Put::Precondition => {
                // Another object has the name: take one made from it.
                dest = target.join(&format!("{}-{}", self.now_ms, name_of(url)))?;
                if !matches!(
                    self.put(kind, &dest, text, None, true).await?,
                    Put::Done { .. }
                ) {
                    return Err(MailError::Rejected("forbidden".into()));
                }
            }
            Put::Gone => {
                return Err(MailError::InvalidReference(
                    "the calendar or address book is gone".into(),
                ));
            }
        }
        self.delete(kind, url).await.or_else(|e| match e {
            MailError::NotFound => Ok(()),
            e => Err(e),
        })?;
        Ok(dest)
    }

    /// Before a deletion that cancels the meeting: a server that schedules
    /// sends cancellations only to attendees its copy does not mark
    /// `SCHEDULE-AGENT=CLIENT` (RFC 6638 section 3.2.1.4), so a copy that
    /// marks them is written once more without it, unchanged otherwise. The
    /// reference server sends nothing for that write and the cancellation
    /// for the deletion (checked 2026-12-04). A copy that changed
    /// meanwhile is read again, as for an update.
    async fn open_to_scheduling(&mut self, url: &Url) -> Result<(), MailError> {
        let kind = PimKind::Calendar;
        for _ in 0..WRITE_TRIES {
            let Some((text, etag)) = self.fetch(kind, url).await? else {
                return Ok(());
            };
            let Some(open) = icalendar::server_scheduled(&text) else {
                return Ok(());
            };
            if icalendar::read_event(text.as_bytes()).is_ok_and(|b| self.someone_elses(&b)) {
                // An attendee may not change these (`412`).
                return Ok(());
            }
            match self.put(kind, url, open, etag.as_deref(), false).await? {
                Put::Done { .. } | Put::Gone => return Ok(()),
                Put::Precondition => {}
            }
        }
        Err(MailError::Network(
            "the item kept changing on the server".into(),
        ))
    }

    async fn delete(&self, kind: PimKind, url: &Url) -> Result<(), MailError> {
        let (status, _, _) = self
            .send_raw(kind, "DELETE", url.clone(), String::new(), None, Vec::new())
            .await?;
        match status {
            200..=299 => Ok(()),
            404 | 410 => Err(MailError::NotFound),
            403 => Err(MailError::Rejected("forbidden".into())),
            other => Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }

    /// A collection's url from its id; ends with `/`.
    fn collection_url(&self, kind: PimKind, id: &str) -> Result<Url, MailError> {
        let url = self.resolve(kind, id)?;
        if url.path().ends_with('/') {
            Ok(url)
        } else {
            Ok(url.join(&format!("{}/", url.path()))?)
        }
    }

    async fn multistatus(
        &self,
        kind: PimKind,
        method: &str,
        url: Url,
        depth: &str,
        body: String,
    ) -> Result<(Url, Multistatus), MailError> {
        let (status, at, body) = self.report(kind, method, url, depth, body).await?;
        match status {
            207 => Ok((at, xml::multistatus(&body).map_err(protocol)?)),
            403 => Err(MailError::Rejected(request::code::FORBIDDEN.into())),
            404 | 410 => Err(MailError::InvalidReference("the collection is gone".into())),
            other => Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }

    fn listed(&self, kind: PimKind) -> &[Listed] {
        self.listed.get(&kind).map_or(&[], Vec::as_slice)
    }

    fn resolve(&self, kind: PimKind, id: &str) -> Result<Url, MailError> {
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?;
        let url = home.join(id)?;
        if !host_allowed(home, &url) {
            return Err(MailError::Rejected(request::code::OTHER_SITE.into()));
        }
        Ok(url)
    }

    /// Every object of a collection with its etag, by `PROPFIND` depth 1.
    async fn etags(
        &mut self,
        kind: PimKind,
        col: &Listed,
    ) -> Result<BTreeMap<String, String>, MailError> {
        let (_, m) = self
            .multistatus(
                kind,
                "PROPFIND",
                col.url.clone(),
                "1",
                xml::propfind(&["d:getetag", "d:resourcetype"]),
            )
            .await?;
        let mut out = BTreeMap::new();
        for r in m.responses {
            if same_path(&r.href, col.url.path()) || r.status.is_some_and(|s| s != 200) {
                continue;
            }
            if r.prop(DAV, "resourcetype")
                .is_some_and(|t| t.has(DAV, "collection"))
            {
                continue;
            }
            let Ok(url) = col.url.join(&r.href) else {
                continue;
            };
            let etag = r
                .prop(DAV, "getetag")
                .map(|e| e.trimmed().to_owned())
                .unwrap_or_default();
            out.insert(self.object_id(kind, &url, &col.id), etag);
        }
        Ok(out)
    }

    fn object_id(&mut self, kind: PimKind, url: &Url, collection: &str) -> String {
        let id =
            kind_home(&self.address, kind).map_or_else(|| url.as_string(), |h| Self::id_of(h, url));
        self.owner.insert(id.clone(), collection.to_owned());
        id
    }

    /// One `sync-collection` round: changed and removed ids, the new token,
    /// and whether the server truncated the answer (507).
    async fn sync_round(
        &mut self,
        kind: PimKind,
        col: &Listed,
        token: &str,
    ) -> Result<SyncRound, MailError> {
        let (status, _, body) = self
            .report(
                kind,
                "REPORT",
                col.url.clone(),
                "0",
                xml::sync_collection(token),
            )
            .await?;
        match status {
            207 => {}
            // An unknown or expired token (RFC 6578 `valid-sync-token`).
            400 | 403 | 409 | 412 if !token.is_empty() => return Ok(SyncRound::Reset),
            403 => return Err(MailError::Rejected(request::code::FORBIDDEN.into())),
            404 | 410 => return Ok(SyncRound::Reset),
            other => return Err(MailError::Protocol(format!("the server answered {other}"))),
        }
        let m = xml::multistatus(&body).map_err(protocol)?;
        let mut round = Changes {
            token: m.sync_token.clone().unwrap_or_default(),
            ..Changes::default()
        };
        for r in m.responses {
            if same_path(&r.href, col.url.path()) {
                if r.status == Some(507) {
                    round.truncated = true;
                }
                continue;
            }
            let Ok(url) = col.url.join(&r.href) else {
                continue;
            };
            if url.path().ends_with('/') {
                continue;
            }
            let id = self.object_id(kind, &url, &col.id);
            if matches!(r.status, Some(404 | 410)) {
                round.removed.push(id);
            } else {
                round.changed.push(id);
            }
        }
        if round.token.is_empty() {
            return Err(MailError::Protocol("a sync answer without a token".into()));
        }
        Ok(SyncRound::Changes(round))
    }

    /// Every object of a collection, and the collection's state.
    async fn list_collection(
        &mut self,
        kind: PimKind,
        col: &Listed,
    ) -> Result<(Vec<String>, Collection), MailError> {
        if col.sync_token.is_some() {
            let mut ids = Vec::new();
            let mut token = String::new();
            for _ in 0..MAX_ROUNDS {
                match self.sync_round(kind, col, &token).await? {
                    SyncRound::Reset => {
                        return Err(MailError::Protocol(
                            "the server refused a full listing".into(),
                        ));
                    }
                    SyncRound::Changes(c) => {
                        ids.retain(|i| !c.removed.contains(i));
                        ids.extend(c.changed);
                        token = c.token;
                        if !c.truncated {
                            break;
                        }
                    }
                }
            }
            ids.sort();
            ids.dedup();
            Ok((ids, Collection::Token(token)))
        } else {
            let etags = self.etags(kind, col).await?;
            Ok((
                etags.keys().cloned().collect(),
                Collection::Tags {
                    ctag: col.ctag.clone().unwrap_or_default(),
                    etags,
                },
            ))
        }
    }

    fn cap(&mut self, mut ids: Vec<String>) -> Vec<String> {
        if ids.len() > MAX_PER_COLLECTION {
            self.skipped.over_limit += ids.len() - MAX_PER_COLLECTION;
            ids.truncate(MAX_PER_COLLECTION);
        }
        ids
    }

    fn read_object(&mut self, kind: PimKind, data: &str) -> Option<Map<String, Value>> {
        if data.len() > MAX_OBJECT {
            self.skipped.unreadable += 1;
            return None;
        }
        let read = match kind {
            PimKind::Calendar => match icalendar::read_event(data.as_bytes()) {
                Ok(m) => Ok(m),
                Err(icalendar::ObjectError::NotEvent(_)) => {
                    self.skipped.not_events += 1;
                    return None;
                }
                Err(_) => Err(()),
            },
            PimKind::Contacts => vcard::read(data).map_err(|_| ()),
        };
        match read {
            Ok(mut m) => {
                m.remove("id");
                Some(m)
            }
            Err(()) => {
                self.skipped.unreadable += 1;
                None
            }
        }
    }
}

#[derive(Debug, Default)]
struct Changes {
    changed: Vec<String>,
    removed: Vec<String>,
    token: String,
    truncated: bool,
}

#[derive(Debug)]
enum SyncRound {
    Changes(Changes),
    Reset,
}

/// The CSS colour of an Apple `calendar-color` (`#RRGGBB` or `#RRGGBBAA`).
fn colour(text: &str) -> Option<String> {
    let t = text.trim();
    let hex = t.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        8 => Some(format!("#{}", hex[..6].to_ascii_lowercase())),
        _ => None,
    }
}

/// Whether the user may write and delete in a collection, from its
/// `current-user-privilege-set` (RFC 3744 section 5.4); a server that does
/// not say allows both, and a refused write is rolled back.
fn privileges(r: &xml::Response) -> (bool, bool) {
    let Some(set) = r.prop(DAV, "current-user-privilege-set") else {
        return (true, true);
    };
    let mut names = Vec::new();
    for p in set.children_named(DAV, "privilege") {
        for c in &p.children {
            if c.ns == DAV {
                names.push(c.name.as_str());
            }
        }
    }
    let has = |n: &str| names.contains(&n) || names.contains(&"all");
    let write = has("write") || (has("write-content") && has("bind"));
    let delete = has("write") || has("unbind");
    (write, delete)
}

/// Whether a collection holds events: a calendar whose component set, when
/// given, includes `VEVENT`.
fn holds_events(r: &xml::Response) -> bool {
    if !r
        .prop(DAV, "resourcetype")
        .is_some_and(|t| t.has(CALDAV, "calendar"))
    {
        return false;
    }
    match r.prop(CALDAV, "supported-calendar-component-set") {
        Some(set) => set.children_named(CALDAV, "comp").any(|c| {
            c.attr("name")
                .is_some_and(|n| n.eq_ignore_ascii_case("VEVENT"))
        }),
        None => true,
    }
}

/// The resource name of a new collection from its display name: letters
/// and digits in lower case, spaces as `-`, at most 40 characters.
fn slug_of(name: &str) -> String {
    let slug: String = name
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c == ' ' || c == '-' {
                Some('-')
            } else {
                None
            }
        })
        .take(40)
        .collect();
    if slug.trim_matches('-').is_empty() {
        "collection".to_owned()
    } else {
        slug
    }
}

/// The error of a refused `MKCALENDAR` or `MKCOL`.
fn refused_make(status: u16) -> MailError {
    match status {
        401 => MailError::Authentication,
        403 => MailError::Rejected("forbidden".into()),
        507 => MailError::Rejected("overQuota".into()),
        405 | 409 | 415 | 501 => MailError::Unsupported("creating a calendar or address book"),
        s if s >= 500 => MailError::Network(format!("the server answered {s}")),
        other => MailError::Protocol(format!("the server answered {other}")),
    }
}

impl<H: HttpClient> PimBackend for DavAccount<H> {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        kind_home(&self.address, kind)?;
        let calendar = kind == PimKind::Calendar;
        Some(PimCapabilities {
            object_in_several_collections: false,
            find_by_uid: true,
            server_scheduling: calendar && self.server_schedules(),
            imip_scheduling: calendar && !self.server_schedules(),
            server_replies: calendar && self.server_schedules(),
            blobs: false,
        })
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        let Some(home) = kind_home(&self.address, kind).cloned() else {
            return Ok(Vec::new());
        };
        if kind == PimKind::Calendar && self.address.scheduling == Scheduling::Unknown {
            // An account added before slice 4; unknown again after a
            // network failure, so the next sync asks again.
            let auth = self.auth_for(kind)?;
            if let Ok(s) = crate::discover::scheduling(&self.http, &auth, &home).await {
                self.address.scheduling = s;
            }
        }
        let props = [
            "d:resourcetype",
            "d:displayname",
            "d:sync-token",
            "cs:getctag",
            "ap:calendar-color",
            "ap:calendar-order",
            "c:supported-calendar-component-set",
            "d:current-user-privilege-set",
        ];
        let (at, m) = self
            .multistatus(kind, "PROPFIND", home.clone(), "1", xml::propfind(&props))
            .await?;
        let mut listed = Vec::new();
        let mut out = Vec::new();
        for r in &m.responses {
            if same_path(&r.href, at.path()) || r.status.is_some_and(|s| s != 200) {
                continue;
            }
            let fits = match kind {
                PimKind::Calendar => holds_events(r),
                PimKind::Contacts => r
                    .prop(DAV, "resourcetype")
                    .is_some_and(|t| t.has(CARDDAV, "addressbook")),
            };
            if !fits {
                continue;
            }
            let Ok(url) = at.join(&r.href) else {
                continue;
            };
            if !host_allowed(&home, &url) {
                continue;
            }
            let id = Self::id_of(&home, &url);
            let name = r
                .prop(DAV, "displayname")
                .map(|n| n.trimmed().to_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    url.path()
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .map(crate::url::decoded)
                        .unwrap_or_default()
                });
            let (may_write, may_delete) = privileges(r);
            let order = r
                .prop(APPLE, "calendar-order")
                .and_then(|o| o.trimmed().parse::<i64>().ok());
            out.push(RemoteCollection {
                id: RemoteCollectionId(id.clone()),
                name,
                color: r
                    .prop(APPLE, "calendar-color")
                    .and_then(|c| colour(&c.text)),
                sort_order: order.unwrap_or(i64::try_from(out.len()).unwrap_or(i64::MAX)),
                is_default: may_write && !out.iter().any(|c: &RemoteCollection| c.is_default),
                is_visible: true,
                may_write,
                may_delete,
                may_share: false,
                share_with: None,
            });
            listed.push(Listed {
                url,
                id,
                sync_token: r
                    .prop(DAV, "sync-token")
                    .map(|t| t.trimmed().to_owned())
                    .filter(|t| !t.is_empty()),
                ctag: r
                    .prop(CS, "getctag")
                    .map(|t| t.trimmed().to_owned())
                    .filter(|t| !t.is_empty()),
            });
        }
        self.listed.insert(kind, listed);
        if out.is_empty() {
            self.learn_creating(kind, &home).await;
        }
        Ok(out)
    }

    async fn object_state(&mut self, kind: PimKind) -> Result<SyncToken, MailError> {
        let mut state = State {
            at: self.now_ms,
            ..State::default()
        };
        let mut all = Vec::new();
        for col in self.listed(kind).to_vec() {
            let (ids, c) = self.list_collection(kind, &col).await?;
            all.extend(self.cap(ids).into_iter().map(RemoteObjectId));
            state.collections.insert(col.id.clone(), c);
        }
        self.full.insert(kind, all);
        Ok(SyncToken(state.to_text()))
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        let all = self.full.get(&kind).map_or(&[][..], Vec::as_slice);
        let start = after
            .and_then(|c| c.0.parse::<usize>().ok())
            .unwrap_or(0)
            .min(all.len());
        let end = start
            .saturating_add(usize::try_from(limit.max(1)).unwrap_or(usize::MAX))
            .min(all.len());
        Ok(ObjectPage {
            ids: all[start..end].to_vec(),
            next: (end < all.len()).then(|| PageCursor(end.to_string())),
        })
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        let mut by_collection: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for id in ids {
            let col = self.owner.get(&id.0).cloned().unwrap_or_else(|| {
                let trimmed = id.0.trim_end_matches('/');
                trimmed[..=trimmed.rfind('/').unwrap_or(0)].to_owned()
            });
            by_collection.entry(col).or_default().push(id.0.clone());
        }
        let mut out = Vec::new();
        for (col, hrefs) in by_collection {
            let col_url = self.resolve(kind, &col)?;
            for chunk in hrefs.chunks(MULTIGET) {
                let wire: Vec<String> = chunk
                    .iter()
                    .filter_map(|h| self.resolve(kind, h).ok())
                    .map(|u| {
                        if u.host() == col_url.host() {
                            u.path().to_owned()
                        } else {
                            u.as_string()
                        }
                    })
                    .collect();
                let body = xml::multiget(kind == PimKind::Calendar, &wire);
                let (at, m) = match self
                    .multistatus(kind, "REPORT", col_url.clone(), "1", body)
                    .await
                {
                    Ok(x) => x,
                    // The collection went away during the sync: its objects
                    // are reported gone by the next one.
                    Err(MailError::InvalidReference(_)) => continue,
                    Err(e) => return Err(e),
                };
                for r in m.responses {
                    let data = match kind {
                        PimKind::Calendar => r.prop(CALDAV, "calendar-data"),
                        PimKind::Contacts => r.prop(CARDDAV, "address-data"),
                    };
                    let Some(data) = data.map(|d| d.text.clone()) else {
                        continue;
                    };
                    let Ok(url) = at.join(&r.href) else {
                        continue;
                    };
                    let id = self.object_id(kind, &url, &col);
                    if !chunk.contains(&id) {
                        continue;
                    }
                    if let Some(body) = self.read_object(kind, &data) {
                        out.push(RemoteObject {
                            id: RemoteObjectId(id),
                            collections: vec![RemoteCollectionId(col.clone())],
                            body,
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        let Some(mut state) = State::parse(&since.0) else {
            return Ok(ObjectChangesOutcome::Reset);
        };
        if state.reset_due(self.now_ms) {
            return Ok(ObjectChangesOutcome::Reset);
        }
        let listed = self.listed(kind).to_vec();
        // A collection that went away: its objects must be removed, which a
        // full listing does.
        if state
            .collections
            .keys()
            .any(|k| !listed.iter().any(|c| &c.id == k))
        {
            return Ok(ObjectChangesOutcome::Reset);
        }
        let mut changes = ObjectChanges {
            created: Vec::new(),
            updated: Vec::new(),
            destroyed: Vec::new(),
            new_state: since.clone(),
            has_more: false,
        };
        for col in listed {
            match state.collections.get(&col.id).cloned() {
                None => {
                    let (ids, c) = self.list_collection(kind, &col).await?;
                    changes
                        .created
                        .extend(self.cap(ids).into_iter().map(RemoteObjectId));
                    state.collections.insert(col.id.clone(), c);
                }
                Some(Collection::Token(token)) => {
                    if col.sync_token.as_deref() == Some(token.as_str()) {
                        continue;
                    }
                    match self.sync_round(kind, &col, &token).await? {
                        SyncRound::Reset => return Ok(ObjectChangesOutcome::Reset),
                        SyncRound::Changes(c) => {
                            changes
                                .updated
                                .extend(c.changed.into_iter().map(RemoteObjectId));
                            changes
                                .destroyed
                                .extend(c.removed.into_iter().map(RemoteObjectId));
                            changes.has_more |= c.truncated;
                            state
                                .collections
                                .insert(col.id.clone(), Collection::Token(c.token));
                        }
                    }
                }
                Some(Collection::Tags { ctag, etags }) => {
                    if !ctag.is_empty() && col.ctag.as_deref() == Some(ctag.as_str()) {
                        continue;
                    }
                    let now = self.etags(kind, &col).await?;
                    for (id, etag) in &now {
                        match etags.get(id) {
                            None => changes.created.push(RemoteObjectId(id.clone())),
                            Some(old) if old != etag || etag.is_empty() => {
                                changes.updated.push(RemoteObjectId(id.clone()));
                            }
                            Some(_) => {}
                        }
                    }
                    for id in etags.keys().filter(|id| !now.contains_key(*id)) {
                        changes.destroyed.push(RemoteObjectId(id.clone()));
                    }
                    state.collections.insert(
                        col.id.clone(),
                        Collection::Tags {
                            ctag: col.ctag.clone().unwrap_or_default(),
                            etags: now,
                        },
                    );
                }
            }
        }
        changes.new_state = SyncToken(state.to_text());
        Ok(ObjectChangesOutcome::Changes(changes))
    }

    async fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        if self.listed(kind).is_empty() {
            self.list_collections(kind).await?;
        }
        let wanted = object_name(kind, uid);
        let mut hits = Vec::new();
        for col in self.listed(kind).to_vec() {
            let (_, m) = match self
                .multistatus(
                    kind,
                    "REPORT",
                    col.url.clone(),
                    "1",
                    xml::uid_query(kind == PimKind::Calendar, uid),
                )
                .await
            {
                Ok(x) => x,
                Err(MailError::InvalidReference(_)) => continue,
                Err(e) => return Err(e),
            };
            for r in m.responses {
                if same_path(&r.href, col.url.path()) || r.status.is_some_and(|s| s != 200) {
                    continue;
                }
                if let Ok(url) = col.url.join(&r.href) {
                    let id = self.object_id(kind, &url, &col.id);
                    if name_of(&url) == wanted {
                        return Ok(Some(RemoteObjectId(id)));
                    }
                    hits.push(id);
                }
            }
        }
        // A calendar's text match is a substring match: an object named
        // after the uid was taken above; otherwise the only hit.
        Ok((hits.len() == 1)
            .then(|| hits.pop())
            .flatten()
            .map(RemoteObjectId))
    }

    async fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        let agent = self.agent(notify);
        let col = collections
            .first()
            .ok_or_else(|| MailError::InvalidReference("no calendar or address book".into()))?;
        let col_url = self.collection_url(kind, &col.0)?;
        let uid = body.get("uid").and_then(Value::as_str).unwrap_or_default();
        let url = col_url.join(&object_name(kind, uid))?;
        let text = self.encode(kind, body, None, &[], agent)?;
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?
            .clone();
        match self.put(kind, &url, text, None, true).await? {
            Put::Done { location } => {
                let at = match location {
                    Some(l) => url.join(&l)?,
                    None => url,
                };
                Ok(RemoteObjectId(Self::id_of(&home, &at)))
            }
            Put::Precondition => {
                // It exists: an earlier attempt reached the server (its
                // answer was lost). Write the whole body over it.
                match self.write_update(kind, &url, body, agent).await? {
                    Updated::Done => Ok(RemoteObjectId(Self::id_of(&home, &url))),
                    Updated::Gone => Err(MailError::Network(
                        "the item vanished while it was saved".into(),
                    )),
                }
            }
            Put::Gone => Err(MailError::InvalidReference(
                "the calendar or address book is gone".into(),
            )),
        }
    }

    async fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> Result<(), MailError> {
        let agent = self.agent(notify);
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?
            .clone();
        let mut url = self.resolve(kind, &id.0)?;
        let target = match collections.and_then(<[RemoteCollectionId]>::first) {
            Some(c) => Some(self.collection_url(kind, &c.0)?),
            None => None,
        };
        let updated = if patch.is_empty() {
            Updated::Done
        } else {
            if kind == PimKind::Calendar && agent == Agent::Server {
                // The reference server sends no update for a change whose
                // copy marked the attendees `SCHEDULE-AGENT=CLIENT` (an
                // earlier save without sending), so they are unmarked
                // first (checked 2026-12-04).
                self.open_to_scheduling(&url).await?;
            }
            self.write_update(kind, &url, patch, agent).await?
        };
        if matches!(updated, Updated::Gone) {
            // A move whose answer was lost leaves the object in the target.
            let Some(t) = &target else {
                return Err(MailError::NotFound);
            };
            let there = t.join(&name_of(&url))?;
            if there == url {
                return Err(MailError::NotFound);
            }
            let found = if patch.is_empty() {
                self.fetch(kind, &there).await?.is_some()
            } else {
                matches!(
                    self.write_update(kind, &there, patch, agent).await?,
                    Updated::Done
                )
            };
            if !found {
                return Err(MailError::NotFound);
            }
            url = there;
        }
        if let Some(t) = &target
            && !same_path(parent_of(&url)?.path(), t.path())
        {
            url = self.move_to(kind, &url, t).await?;
        }
        let now = Self::id_of(&home, &url);
        if now != id.0 {
            self.moved.insert(id.0.clone(), now);
        }
        Ok(())
    }

    fn moved_id(&mut self, _kind: PimKind, id: &RemoteObjectId) -> Option<RemoteObjectId> {
        self.moved.remove(&id.0).map(RemoteObjectId)
    }

    async fn set_collection_color(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        color: &str,
    ) -> Result<(), MailError> {
        if kind != PimKind::Calendar {
            return Err(MailError::Unsupported("colours of address books"));
        }
        let url = self.collection_url(kind, &id.0)?;
        // Apple's form, `#RRGGBBAA`, which other clients read too.
        let hex = color.trim().trim_start_matches('#').to_ascii_uppercase();
        let value = if hex.len() == 6 {
            format!("#{hex}FF")
        } else {
            format!("#{hex}")
        };
        let (status, _, body) = self
            .send_raw(
                kind,
                "PROPPATCH",
                url,
                xml::set_color(&value),
                None,
                Vec::new(),
            )
            .await?;
        match status {
            207 => {
                let m = xml::multistatus(&body).map_err(protocol)?;
                if m.responses
                    .iter()
                    .any(|r| r.prop(APPLE, "calendar-color").is_some())
                {
                    Ok(())
                } else {
                    Err(MailError::Rejected("forbidden".into()))
                }
            }
            200 | 204 => Ok(()),
            404 | 410 => Err(MailError::NotFound),
            403 => Err(MailError::Rejected("forbidden".into())),
            other => Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }

    async fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?
            .clone();
        let slug = slug_of(name);
        for n in 0..5 {
            let segment = if n == 0 {
                format!("{slug}-{}/", self.now_ms)
            } else {
                format!("{slug}-{}-{n}/", self.now_ms)
            };
            let (url, status) = self.make_at(kind, &home, &segment, name).await?;
            match status {
                200..=299 => return Ok(RemoteCollectionId(Self::id_of(&home, &url))),
                // The name is taken (or an earlier attempt made it).
                405 if n < 4 => {}
                other => return Err(refused_make(other)),
            }
        }
        Err(MailError::Unsupported(
            "creating a calendar or address book",
        ))
    }

    async fn create_collection_keyed(
        &mut self,
        kind: PimKind,
        name: &str,
        key: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        let home = kind_home(&self.address, kind)
            .ok_or(MailError::Unsupported("this kind on this account"))?
            .clone();
        let key: String = key
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(32)
            .collect();
        let segment = format!("{}-{key}/", slug_of(name));
        let (url, status) = self.make_at(kind, &home, &segment, name).await?;
        match status {
            200..=299 => Ok(RemoteCollectionId(Self::id_of(&home, &url))),
            // Something is there already: the collection an earlier attempt
            // made (its answer was lost), as the key is this create's own;
            // otherwise the server refuses to create one there.
            405 | 409 if self.collection_at(kind, &url).await? => {
                Ok(RemoteCollectionId(Self::id_of(&home, &url)))
            }
            other => Err(refused_make(other)),
        }
    }

    async fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> Result<(), MailError> {
        let url = self.resolve(kind, &id.0)?;
        if kind == PimKind::Calendar && self.agent(notify) == Agent::Server {
            self.open_to_scheduling(&url).await?;
        }
        // Unconditional, as JMAP's destroy is.
        self.delete(kind, &url).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_stamps() {
        assert_eq!(object_name(PimKind::Calendar, "abc-1"), "abc-1.ics");
        let hashed = object_name(PimKind::Contacts, "urn:uuid:x@y");
        assert!(hashed.starts_with("nomailer-") && hashed.ends_with(".vcf"));
        assert_eq!(hashed, object_name(PimKind::Contacts, "urn:uuid:x@y"));
        assert_eq!(stamp(1_793_000_000_000), "20261026T073320Z");
        assert_eq!(stamp(0), "19700101T000000Z");
    }

    #[test]
    fn colours_are_css() {
        assert_eq!(colour("#FF2968FF").as_deref(), Some("#ff2968"));
        assert_eq!(colour(" #1BADF8 ").as_deref(), Some("#1badf8"));
        assert_eq!(colour("red"), None);
    }
}
