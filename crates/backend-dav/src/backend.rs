//! A DAV account as a Calendar and Contacts backend, read-only in slice 1
//! (D83, "Sync").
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

use std::collections::{BTreeMap, HashMap};

use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
use nomailer_core::backend::pim::{
    ObjectChanges, ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind,
    RemoteCollection, RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::pim::{icalendar, vcard};
use nomailer_core::shell::HttpClient;
use serde_json::{Map, Value};

use crate::address::DavAddress;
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
    skipped: Skipped,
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
            skipped: Skipped::default(),
        }
    }

    /// What this backend left out since it was made.
    #[must_use]
    pub fn skipped(&self) -> Skipped {
        self.skipped
    }

    /// Credentials for the kind's home: they were confirmed for it.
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
            },
        )
        .await?;
        Ok((got.response.status, got.url, got.response.body))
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

impl<H: HttpClient> PimBackend for DavAccount<H> {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        kind_home(&self.address, kind)?;
        Some(PimCapabilities {
            object_in_several_collections: false,
            find_by_uid: false,
            server_scheduling: false,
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
        let props = [
            "d:resourcetype",
            "d:displayname",
            "d:sync-token",
            "cs:getctag",
            "ap:calendar-color",
            "ap:calendar-order",
            "c:supported-calendar-component-set",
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
                is_default: out.is_empty(),
                is_visible: true,
                may_write: false,
                may_delete: false,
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
        Err(MailError::Unsupported("changing CalDAV and CardDAV data"))
    }

    async fn update_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _collections: Option<&[RemoteCollectionId]>,
        _patch: &Map<String, Value>,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("changing CalDAV and CardDAV data"))
    }

    async fn set_collection_color(
        &mut self,
        _kind: PimKind,
        _id: &RemoteCollectionId,
        _color: &str,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("changing CalDAV and CardDAV data"))
    }

    async fn destroy_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("changing CalDAV and CardDAV data"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_css() {
        assert_eq!(colour("#FF2968FF").as_deref(), Some("#ff2968"));
        assert_eq!(colour(" #1BADF8 ").as_deref(), Some("#1badf8"));
        assert_eq!(colour("red"), None);
    }
}
