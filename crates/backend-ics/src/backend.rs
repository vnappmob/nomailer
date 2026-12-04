//! The subscription as a Calendar backend: one read-only calendar, filled
//! from one conditional GET per sync.
//!
//! The generic PIM sync (`pim::sync`) calls `list_collections` first, which
//! fetches the file (conditionally when a state is known); the other
//! methods answer from that one fetch. A 304, or a 200 whose body hashes to
//! the stored state, is no change; any other 200 is reported as a reset, so
//! the sync replaces the stored events and removes the vanished ones.

use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
use nomailer_core::backend::pim::{
    ObjectChanges, ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind,
    RemoteCollection, RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use serde_json::{Map, Value};

use crate::address::{Address, AddressError};
use crate::feed::{self, Feed, FeedError, MAX_BODY};
use crate::state::{State, sha256_hex};

/// The server id of the subscription's one calendar.
pub const CALENDAR_ID: &str = "calendar";

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;

/// Codes carried by [`MailError::Rejected`], told apart by [`describe`].
pub mod code {
    /// 401 or 403.
    pub const REFUSED: &str = "subscription.refused";
    /// 404 or 410.
    pub const NOT_FOUND: &str = "subscription.notFound";
    /// Not an iCalendar file.
    pub const NOT_CALENDAR: &str = "subscription.notCalendar";
    /// Past the size or event limit.
    pub const TOO_LARGE: &str = "subscription.tooLarge";
    /// `http:`, also as a redirect target.
    pub const NOT_SECURE: &str = "subscription.notSecure";
    /// Not an address that can be fetched.
    pub const INVALID: &str = "subscription.invalid";
}

/// What the user reads for a failure of a subscription, or `None` for a
/// failure that is described as for any account (network errors).
#[must_use]
pub fn describe(e: &MailError) -> Option<&'static str> {
    let MailError::Rejected(c) = e else {
        return None;
    };
    Some(match c.as_str() {
        code::REFUSED => {
            "The calendar's address was refused. Check the address or ask for a new one."
        }
        code::NOT_FOUND => "No calendar was found at this address.",
        code::NOT_CALENDAR => "This address does not return a calendar.",
        code::TOO_LARGE => "This calendar is too large to subscribe to.",
        code::NOT_SECURE => AddressError::NotSecure.message(),
        code::INVALID => AddressError::Invalid.message(),
        _ => return None,
    })
}

impl From<AddressError> for MailError {
    fn from(e: AddressError) -> Self {
        Self::Rejected(
            match e {
                AddressError::NotSecure => code::NOT_SECURE,
                AddressError::Invalid => code::INVALID,
            }
            .to_owned(),
        )
    }
}

fn feed_error(e: FeedError) -> MailError {
    MailError::Rejected(
        match e {
            FeedError::NotCalendar => code::NOT_CALENDAR,
            FeedError::TooLarge => code::TOO_LARGE,
        }
        .to_owned(),
    )
}

/// What a calendar file looked like when it was tried before saving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// The calendar's own name, when the file gives one.
    pub name: Option<String>,
    /// Its colour as `#rrggbb`, when the file gives one.
    pub colour: Option<String>,
    /// Events in the file (a recurring series counts once).
    pub events: usize,
    /// The refresh interval that will be used, in seconds.
    pub refresh: i64,
}

/// Fetches an address once, as adding a subscription does before anything
/// is saved.
///
/// # Errors
///
/// As a sync of the subscription would fail.
pub async fn preview<H: HttpClient>(http: &H, address: &Address) -> Result<Preview, MailError> {
    match fetch(http, address, None).await? {
        Fetch::NotModified => Err(MailError::Protocol("unexpected 304".into())),
        Fetch::Body { body, .. } => {
            let feed = feed::read(&body).map_err(feed_error)?;
            Ok(Preview {
                name: feed.name,
                colour: feed.colour,
                events: feed.events.len(),
                refresh: feed.refresh,
            })
        }
    }
}

enum Fetch {
    NotModified,
    Body {
        body: Vec<u8>,
        etag: Option<String>,
        modified: Option<String>,
    },
}

fn header<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// One GET, following redirects to `https:` addresses only. Validators of
/// `since` make it conditional.
async fn fetch<H: HttpClient>(
    http: &H,
    address: &Address,
    since: Option<&State>,
) -> Result<Fetch, MailError> {
    let mut at = address.clone();
    for _ in 0..=MAX_REDIRECTS {
        let mut headers = vec![("Accept".to_owned(), "text/calendar, */*;q=0.5".to_owned())];
        if let Some(s) = since {
            if let Some(etag) = &s.etag {
                headers.push(("If-None-Match".into(), etag.clone()));
            }
            if let Some(modified) = &s.modified {
                headers.push(("If-Modified-Since".into(), modified.clone()));
            }
        }
        let response = http
            .send(HttpRequest {
                method: "GET".into(),
                url: at.url().to_owned(),
                headers,
                body: Vec::new(),
                max_body: Some(MAX_BODY),
            })
            .await
            .map_err(|e| match e {
                HttpError::Network(detail) => MailError::Network(detail),
                HttpError::Timeout => {
                    MailError::Network("the server did not answer in time".into())
                }
            })?;
        match response.status {
            200..=299 => {
                if response.body.len() > MAX_BODY {
                    return Err(feed_error(FeedError::TooLarge));
                }
                return Ok(Fetch::Body {
                    etag: header(&response, "ETag").map(str::to_owned),
                    modified: header(&response, "Last-Modified").map(str::to_owned),
                    body: response.body,
                });
            }
            304 if since.is_some() => return Ok(Fetch::NotModified),
            301 | 302 | 303 | 307 | 308 => {
                let location = header(&response, "Location")
                    .ok_or_else(|| MailError::Protocol("a redirect without a location".into()))?;
                at = at.redirect(location)?;
            }
            401 | 403 => return Err(MailError::Rejected(code::REFUSED.into())),
            404 | 410 => return Err(MailError::Rejected(code::NOT_FOUND.into())),
            429 | 500..=599 => {
                return Err(MailError::Network(format!(
                    "the server answered {}",
                    response.status
                )));
            }
            other => return Err(MailError::Protocol(format!("the server answered {other}"))),
        }
    }
    Err(MailError::Protocol("too many redirects".into()))
}

enum Fetched {
    NotModified,
    Feed { feed: Feed, state: State },
}

/// A subscribed calendar on the shell's HTTP client.
pub struct Subscription<H> {
    http: H,
    address: Address,
    name: String,
    now: i64,
    since: Option<State>,
    fetched: Option<Fetched>,
}

impl<H: HttpClient> Subscription<H> {
    /// A subscription to `address`, shown as `name` (the account's name).
    /// `since` is the stored sync state, `now` the time in milliseconds since
    /// the Unix epoch. Nothing is fetched until the first call.
    #[must_use]
    pub fn new(http: H, address: Address, name: String, since: Option<&str>, now: i64) -> Self {
        Self {
            http,
            address,
            name,
            now,
            since: since.and_then(State::parse),
            fetched: None,
        }
    }

    /// Fetches the file once, conditionally on the known state.
    async fn ensure_fetched(&mut self) -> Result<(), MailError> {
        if self.fetched.is_none() {
            let got = fetch(&self.http, &self.address, self.since.as_ref()).await?;
            self.fetched = Some(self.read(got)?);
        }
        Ok(())
    }

    /// Fetches the whole file when the last fetch only said it had not
    /// changed.
    async fn ensure_feed(&mut self) -> Result<(&Feed, &State), MailError> {
        self.ensure_fetched().await?;
        if matches!(self.fetched, Some(Fetched::NotModified)) {
            let got = fetch(&self.http, &self.address, None).await?;
            self.fetched = Some(self.read(got)?);
        }
        match &self.fetched {
            Some(Fetched::Feed { feed, state }) => Ok((feed, state)),
            _ => Err(MailError::Protocol("the calendar could not be read".into())),
        }
    }

    fn read(&self, got: Fetch) -> Result<Fetched, MailError> {
        match got {
            Fetch::NotModified => Ok(Fetched::NotModified),
            Fetch::Body {
                body,
                etag,
                modified,
            } => {
                let feed = feed::read(&body).map_err(feed_error)?;
                let state = State {
                    etag,
                    modified,
                    sha: sha256_hex(&body),
                    at: self.now,
                    every: feed.refresh,
                };
                Ok(Fetched::Feed { feed, state })
            }
        }
    }

    fn unsupported() -> MailError {
        MailError::Unsupported("changing a subscribed calendar")
    }
}

fn calendar_only(kind: PimKind) -> Result<(), MailError> {
    match kind {
        PimKind::Calendar => Ok(()),
        PimKind::Contacts => Err(MailError::Unsupported(
            "contacts of a calendar subscription",
        )),
    }
}

impl<H: HttpClient> PimBackend for Subscription<H> {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        (kind == PimKind::Calendar).then_some(PimCapabilities {
            object_in_several_collections: false,
            find_by_uid: false,
            server_scheduling: false,
            imip_scheduling: false,
            server_replies: false,
            blobs: false,
        })
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        calendar_only(kind)?;
        self.ensure_fetched().await?;
        Ok(vec![RemoteCollection {
            id: RemoteCollectionId(CALENDAR_ID.into()),
            name: self.name.clone(),
            // The calendar takes the account's colour, which the user
            // chooses; a `COLOR` of the file only proposes it when
            // subscribing.
            color: None,
            sort_order: 0,
            is_default: false,
            is_visible: true,
            may_write: false,
            may_delete: false,
            may_share: false,
            share_with: None,
        }])
    }

    async fn object_state(&mut self, kind: PimKind) -> Result<SyncToken, MailError> {
        calendar_only(kind)?;
        Ok(self.ensure_feed().await?.1.token())
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        calendar_only(kind)?;
        let (feed, _) = self.ensure_feed().await?;
        let start = match after {
            Some(c) => {
                c.0.parse::<usize>()
                    .map_err(|_| MailError::InvalidReference("page cursor".into()))?
            }
            None => 0,
        };
        let limit = usize::try_from(limit).unwrap_or(usize::MAX).max(1);
        let ids: Vec<RemoteObjectId> = feed
            .events
            .iter()
            .skip(start)
            .take(limit)
            .map(|(id, _)| RemoteObjectId(id.clone()))
            .collect();
        let end = start + ids.len();
        Ok(ObjectPage {
            next: (end < feed.events.len()).then(|| PageCursor(end.to_string())),
            ids,
        })
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        calendar_only(kind)?;
        let (feed, _) = self.ensure_feed().await?;
        let by_id: std::collections::HashMap<&str, &Map<String, Value>> = feed
            .events
            .iter()
            .map(|(id, body)| (id.as_str(), body))
            .collect();
        Ok(ids
            .iter()
            .filter_map(|id| {
                by_id.get(id.0.as_str()).map(|body| RemoteObject {
                    id: id.clone(),
                    collections: vec![RemoteCollectionId(CALENDAR_ID.into())],
                    body: (*body).clone(),
                })
            })
            .collect())
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        calendar_only(kind)?;
        let Some(known) = State::parse(&since.0) else {
            return Ok(ObjectChangesOutcome::Reset);
        };
        if self.fetched.is_none() {
            self.since = Some(known.clone());
        }
        self.ensure_fetched().await?;
        let unchanged = |new_state: SyncToken| {
            ObjectChangesOutcome::Changes(ObjectChanges {
                created: Vec::new(),
                updated: Vec::new(),
                destroyed: Vec::new(),
                new_state,
                has_more: false,
            })
        };
        Ok(match &self.fetched {
            Some(Fetched::NotModified) => unchanged(
                State {
                    at: self.now,
                    ..known
                }
                .token(),
            ),
            Some(Fetched::Feed { state, .. }) if state.sha == known.sha => unchanged(state.token()),
            _ => ObjectChangesOutcome::Reset,
        })
    }

    async fn find_object(
        &mut self,
        _kind: PimKind,
        _uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        Ok(None)
    }

    async fn create_object(
        &mut self,
        _kind: PimKind,
        _collections: &[RemoteCollectionId],
        _body: &Map<String, Value>,
        _notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        Err(Self::unsupported())
    }

    async fn update_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _collections: Option<&[RemoteCollectionId]>,
        _patch: &Map<String, Value>,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(Self::unsupported())
    }

    async fn set_collection_color(
        &mut self,
        _kind: PimKind,
        _id: &RemoteCollectionId,
        _color: &str,
    ) -> Result<(), MailError> {
        Err(Self::unsupported())
    }

    async fn destroy_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(Self::unsupported())
    }
}
