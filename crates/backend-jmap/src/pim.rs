//! Calendars and contacts over JMAP (P3, D14, D29): `Calendar`,
//! `CalendarEvent`, `AddressBook` and `ContactCard` on the same connection
//! as mail. See the architecture document, "P3: calendar and contacts
//! core", "Backend".
//!
//! Bodies are passed through as the server sends them, without `id` and the
//! collection map, and written back in the server's own shapes (a single
//! `recurrenceRule`, D14). Writes ask the server to send scheduling
//! messages (`sendSchedulingMessages`) only when the core passes `notify`;
//! free/busy uses `Principal/getAvailability`. See the architecture
//! document, "P3: sending invitations and free/busy".

use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
use nomailer_core::backend::pim::{
    Availability, BusyPeriod, BusyStatus, ObjectChanges, ObjectChangesOutcome, ObjectPage,
    PimBackend, PimCapabilities, PimKind, RemoteCollection, RemoteCollectionId, RemoteObject,
    RemoteObjectId,
};
use nomailer_core::shell::HttpClient;
use serde_json::{Map, Value, json};

use crate::backend::JmapMailBackend;
use crate::client::{
    CAP_AVAILABILITY, CAP_CALENDARS, CAP_CONTACTS, CAP_PRINCIPALS, MethodError, MethodResult,
    expect_ok, method_error,
};

/// Objects per `get` when the server states no limit (RFC 8620 requires at
/// least 500).
const DEFAULT_GET: u64 = 500;

/// Changes per `changes` call.
const MAX_CHANGES: u64 = 500;

/// The JMAP names of one kind.
struct Names {
    capability: &'static str,
    collection: &'static str,
    object: &'static str,
    /// The object's property naming its collections.
    member_of: &'static str,
}

fn names(kind: PimKind) -> Names {
    match kind {
        PimKind::Calendar => Names {
            capability: CAP_CALENDARS,
            collection: "Calendar",
            object: "CalendarEvent",
            member_of: "calendarIds",
        },
        PimKind::Contacts => Names {
            capability: CAP_CONTACTS,
            collection: "AddressBook",
            object: "ContactCard",
            member_of: "addressBookIds",
        },
    }
}

fn flag(object: &Value, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

/// A calendar or address book from its `get` entry.
fn collection(kind: PimKind, c: &Value) -> Option<RemoteCollection> {
    let rights = c.get("myRights").cloned().unwrap_or(Value::Null);
    let (may_write, is_visible) = match kind {
        PimKind::Calendar => (
            flag(&rights, "mayWriteAll").or(flag(&rights, "mayWriteOwn")),
            flag(c, "isVisible"),
        ),
        PimKind::Contacts => (flag(&rights, "mayWrite"), flag(c, "isSubscribed")),
    };
    Some(RemoteCollection {
        may_share: flag(&rights, "mayShare").unwrap_or(false),
        share_with: crate::backend::share_with(c.get("shareWith")),
        id: RemoteCollectionId(c.get("id")?.as_str()?.to_owned()),
        name: c
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        color: c.get("color").and_then(Value::as_str).map(str::to_owned),
        sort_order: c.get("sortOrder").and_then(Value::as_i64).unwrap_or(0),
        is_default: flag(c, "isDefault").unwrap_or(false),
        is_visible: is_visible.unwrap_or(true),
        // A server that sends no rights is taken to allow what it allows;
        // it refuses a write it does not.
        may_write: may_write.unwrap_or(true),
        may_delete: flag(&rights, "mayDelete").unwrap_or(true),
    })
}

/// An event or card from its `get` entry.
fn object(names: &Names, entry: &Value) -> Option<RemoteObject> {
    let mut body = entry.as_object()?.clone();
    let id = body.remove("id")?.as_str()?.to_owned();
    let collections = body
        .remove(names.member_of)
        .and_then(|m| m.as_object().cloned())
        .map(|m| {
            m.into_iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| RemoteCollectionId(k))
                .collect()
        })
        .unwrap_or_default();
    Some(RemoteObject {
        id: RemoteObjectId(id),
        collections,
        body,
    })
}

fn ids(value: &Value, key: &str) -> Vec<RemoteObjectId> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| RemoteObjectId(s.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn membership(collections: &[RemoteCollectionId]) -> Value {
    Value::Object(
        collections
            .iter()
            .map(|c| (c.0.clone(), Value::Bool(true)))
            .collect(),
    )
}

/// The `SetError` type of a refused create, update or destroy, if any.
fn refusal<'a>(value: &'a Value, key: &str, id: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(|m| m.get(id))
        .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
}

fn set_error(kind: &str) -> MailError {
    match kind {
        "notFound" => MailError::NotFound,
        "serverFail" | "serverUnavailable" | "rateLimit" => {
            MailError::Network("the server could not make the change for now".into())
        }
        other => MailError::Rejected(other.to_owned()),
    }
}

impl<H: HttpClient> JmapMailBackend<H> {
    fn pim_account(&self, kind: PimKind) -> Result<String, MailError> {
        let session = self.client().session();
        match kind {
            PimKind::Calendar => session.calendars_account_id.clone(),
            PimKind::Contacts => session.contacts_account_id.clone(),
        }
        .ok_or(MailError::Unsupported("calendars or contacts"))
    }

    /// One method call naming the kind's capability, with HTTP 404 from the
    /// API endpoint reported as a network error rather than as the object
    /// being gone.
    async fn pim_call(
        &self,
        kind: PimKind,
        method: &str,
        args: Value,
    ) -> Result<Result<Value, MethodError>, MailError> {
        let mut results = self
            .client()
            .call_using(&[names(kind).capability], &[(method, args)])
            .await
            .map_err(|e| match e {
                MailError::NotFound => {
                    MailError::Network("the server's API address was not found".into())
                }
                other => other,
            })?;
        Ok(results.remove(0))
    }

    async fn pim_ok(&self, kind: PimKind, method: &str, args: Value) -> Result<Value, MailError> {
        expect_ok(self.pim_call(kind, method, args).await?, method)
    }

    async fn pim_set(
        &self,
        kind: PimKind,
        mut args: Value,
        notify: bool,
    ) -> Result<Value, MailError> {
        if kind == PimKind::Calendar
            && let Value::Object(a) = &mut args
        {
            a.insert("sendSchedulingMessages".into(), Value::Bool(notify));
        }
        let method = format!("{}/set", names(kind).object);
        self.pim_ok(kind, &method, args).await
    }
}

impl<H: HttpClient> PimBackend for JmapMailBackend<H> {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        self.pim_account(kind).ok().map(|_| PimCapabilities {
            object_in_several_collections: true,
            find_by_uid: true,
            // The server sends iTIP for calendar writes that ask for it
            // (checked on the reference server, 2026-11-21).
            server_scheduling: kind == PimKind::Calendar,
            imip_scheduling: false,
            server_replies: false,
            // Upload and download of blobs, checked on the reference
            // server for event links and card media (2026-11-23).
            blobs: true,
        })
    }

    async fn upload_blob(
        &mut self,
        kind: PimKind,
        content_type: &str,
        data: Vec<u8>,
    ) -> Result<String, MailError> {
        let account = self.pim_account(kind)?;
        self.client().upload_to(&account, content_type, data).await
    }

    async fn download_blob(
        &mut self,
        kind: PimKind,
        blob_id: &str,
        content_type: &str,
    ) -> Result<Vec<u8>, MailError> {
        let account = self.pim_account(kind)?;
        self.client()
            .download_from(&account, blob_id, "file", content_type)
            .await
    }

    fn max_upload(&self) -> Option<u64> {
        self.client().session().max_size_upload
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        let n = names(kind);
        let method = format!("{}/get", n.collection);
        let value = match self
            .pim_call(
                kind,
                &method,
                json!({ "accountId": self.pim_account(kind)? }),
            )
            .await?
        {
            Ok(v) => v,
            // The reference server answers this for a shared account with
            // nothing of the kind shared, though it lists the capability:
            // read as "nothing shared" (cards p4-16, p4-17).
            Err(e) if e.kind == "accountNotSupportedByMethod" && self.is_linked() => {
                return Ok(Vec::new());
            }
            Err(e) => return Err(crate::client::method_error(&e, &method)),
        };
        Ok(value
            .get("list")
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(|c| collection(kind, c)).collect())
            .unwrap_or_default())
    }

    async fn object_state(&mut self, kind: PimKind) -> Result<SyncToken, MailError> {
        let method = format!("{}/get", names(kind).object);
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({ "accountId": self.pim_account(kind)?, "ids": [] }),
            )
            .await?;
        value
            .get("state")
            .and_then(Value::as_str)
            .map(|s| SyncToken(s.to_owned()))
            .ok_or_else(|| MailError::Protocol(format!("{method} without state")))
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        let position: u64 = match after {
            Some(c) => {
                c.0.parse()
                    .map_err(|_| MailError::InvalidReference("page cursor".into()))?
            }
            None => 0,
        };
        let method = format!("{}/query", names(kind).object);
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({
                    "accountId": self.pim_account(kind)?,
                    "position": position,
                    "limit": limit,
                    "calculateTotal": true,
                }),
            )
            .await?;
        let ids = ids(&value, "ids");
        let end = position + ids.len() as u64;
        let more = match value.get("total").and_then(Value::as_u64) {
            Some(total) => end < total,
            None => ids.len() as u64 >= u64::from(limit),
        };
        Ok(ObjectPage {
            next: (more && !ids.is_empty()).then(|| PageCursor(end.to_string())),
            ids,
        })
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        wanted: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        let n = names(kind);
        let method = format!("{}/get", n.object);
        let batch = self
            .client()
            .session()
            .max_objects_in_get
            .unwrap_or(DEFAULT_GET)
            .clamp(1, DEFAULT_GET);
        let batch = usize::try_from(batch).unwrap_or(1);
        let mut out = Vec::with_capacity(wanted.len());
        for chunk in wanted.chunks(batch) {
            let list: Vec<&str> = chunk.iter().map(|i| i.0.as_str()).collect();
            let value = self
                .pim_ok(
                    kind,
                    &method,
                    json!({ "accountId": self.pim_account(kind)?, "ids": list }),
                )
                .await?;
            out.extend(
                value
                    .get("list")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(|e| object(&n, e)).collect::<Vec<_>>())
                    .unwrap_or_default(),
            );
        }
        Ok(out)
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        let method = format!("{}/changes", names(kind).object);
        let result = self
            .pim_call(
                kind,
                &method,
                json!({
                    "accountId": self.pim_account(kind)?,
                    "sinceState": since.0,
                    "maxChanges": MAX_CHANGES,
                }),
            )
            .await?;
        let value = match result {
            Ok(v) => v,
            // The reference server answers a state it no longer knows with
            // `invalidArguments` (checked 2026-11-21); RFC 8620 names
            // `cannotCalculateChanges`.
            Err(e)
                if matches!(
                    e.kind.as_str(),
                    "cannotCalculateChanges" | "invalidArguments"
                ) =>
            {
                return Ok(ObjectChangesOutcome::Reset);
            }
            Err(e) => return Err(method_error(&e, &method)),
        };
        Ok(ObjectChangesOutcome::Changes(ObjectChanges {
            created: ids(&value, "created"),
            updated: ids(&value, "updated"),
            destroyed: ids(&value, "destroyed"),
            new_state: value
                .get("newState")
                .and_then(Value::as_str)
                .map(|s| SyncToken(s.to_owned()))
                .ok_or_else(|| MailError::Protocol(format!("{method} without newState")))?,
            has_more: flag(&value, "hasMoreChanges").unwrap_or(false),
        }))
    }

    async fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        let method = format!("{}/query", names(kind).object);
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({ "accountId": self.pim_account(kind)?, "filter": { "uid": uid } }),
            )
            .await?;
        Ok(ids(&value, "ids").into_iter().next())
    }

    async fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        let n = names(kind);
        let mut create = body.clone();
        create.remove("id");
        create.insert(n.member_of.into(), membership(collections));
        let value = self
            .pim_set(
                kind,
                json!({ "accountId": self.pim_account(kind)?, "create": { "new": create } }),
                notify,
            )
            .await?;
        if let Some(kind) = refusal(&value, "notCreated", "new") {
            return Err(set_error(kind));
        }
        value
            .get("created")
            .and_then(|c| c.get("new"))
            .and_then(|c| c.get("id"))
            .and_then(Value::as_str)
            .map(|id| RemoteObjectId(id.to_owned()))
            .ok_or_else(|| MailError::Protocol(format!("{}/set without the created id", n.object)))
    }

    async fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> Result<(), MailError> {
        let n = names(kind);
        let mut update = patch.clone();
        // The uid and type never change; a server may refuse to be told
        // them again.
        for key in ["id", "uid", "@type", n.member_of] {
            update.remove(key);
        }
        if let Some(c) = collections {
            update.insert(n.member_of.into(), membership(c));
        }
        if update.is_empty() {
            return Ok(());
        }
        let value = self
            .pim_set(
                kind,
                json!({ "accountId": self.pim_account(kind)?, "update": { id.0.as_str(): update } }),
                notify,
            )
            .await?;
        match refusal(&value, "notUpdated", &id.0) {
            None => Ok(()),
            Some(kind) => Err(set_error(kind)),
        }
    }

    async fn set_collection_color(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        color: &str,
    ) -> Result<(), MailError> {
        let method = format!("{}/set", names(kind).collection);
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({
                    "accountId": self.pim_account(kind)?,
                    "update": { id.0.as_str(): { "color": color } },
                }),
            )
            .await?;
        match refusal(&value, "notUpdated", &id.0) {
            None => Ok(()),
            Some(kind) => Err(set_error(kind)),
        }
    }

    async fn set_collection_share(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        principal: &str,
        rights: Option<&nomailer_core::share::Rights>,
    ) -> Result<(), MailError> {
        let method = format!("{}/set", names(kind).collection);
        let all: &[&str] = match kind {
            PimKind::Calendar => &nomailer_core::share::calendar::ALL,
            PimKind::Contacts => &nomailer_core::share::address_book::ALL,
        };
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({
                    "accountId": self.pim_account(kind)?,
                    "update": { id.0.as_str(): {
                        crate::backend::share_path(principal):
                            crate::backend::rights_patch(all, rights),
                    } },
                }),
            )
            .await?;
        match refusal(&value, "notUpdated", &id.0) {
            None => Ok(()),
            Some(kind) => Err(set_error(kind)),
        }
    }

    async fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        let method = format!("{}/set", names(kind).collection);
        let value = self
            .pim_ok(
                kind,
                &method,
                json!({
                    "accountId": self.pim_account(kind)?,
                    "create": { "new": { "name": name } },
                }),
            )
            .await?;
        if let Some(kind) = refusal(&value, "notCreated", "new") {
            return Err(set_error(kind));
        }
        value
            .get("created")
            .and_then(|c| c.get("new"))
            .and_then(|c| c.get("id"))
            .and_then(Value::as_str)
            .map(|id| RemoteCollectionId(id.to_owned()))
            .ok_or_else(|| MailError::Protocol(format!("{method} without the created id")))
    }

    async fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> Result<(), MailError> {
        let value = self
            .pim_set(
                kind,
                json!({ "accountId": self.pim_account(kind)?, "destroy": [id.0] }),
                notify,
            )
            .await?;
        match refusal(&value, "notDestroyed", &id.0) {
            None => Ok(()),
            Some(kind) => Err(set_error(kind)),
        }
    }

    async fn availability(
        &mut self,
        addresses: &[String],
        own: &[String],
        from: i64,
        until: i64,
    ) -> Result<Vec<Availability>, MailError> {
        let session = self.client().session();
        let Some(account) = session.availability_account_id.clone() else {
            return Ok(vec![Availability::NotAvailable; addresses.len()]);
        };
        let me = session.current_user_principal_id.clone();
        let using = [CAP_CALENDARS, CAP_PRINCIPALS, CAP_AVAILABILITY];
        // The reference server does not resolve a back-reference in
        // `Principal/getAvailability` (checked 2026-11-23), so the other
        // addresses are looked up first and asked by id in a second request.
        let calls = availability_calls(&account, me.as_deref(), addresses, own, from, until);
        if calls.is_empty() {
            return Ok(vec![Availability::NotAvailable; addresses.len()]);
        }
        let results = self.client().call_using(&using, &named(&calls)).await?;
        let mut out = read_availability(addresses.len(), &calls, &results);
        let found = found_principals(&calls, &results);
        if !found.is_empty() {
            let by_id = availability_by_id(&account, &found, from, until);
            let results = self.client().call_using(&using, &named(&by_id)).await?;
            for (i, a) in read_availability(addresses.len(), &by_id, &results)
                .into_iter()
                .enumerate()
            {
                if matches!(a, Availability::Busy(_)) {
                    out[i] = a;
                }
            }
        }
        Ok(out)
    }
}

fn named(calls: &[AvailabilityCall]) -> Vec<(&str, Value)> {
    calls
        .iter()
        .map(|(name, args, _)| (*name, args.clone()))
        .collect()
}

/// One call of a free/busy request: method, arguments, and for a
/// `Principal/getAvailability` the index of the address it answers.
type AvailabilityCall = (&'static str, Value, Option<usize>);

/// `YYYY-MM-DDTHH:MM:SSZ` of seconds since the Unix epoch.
fn utc_text(seconds: i64) -> String {
    format!("{}Z", nomailer_core::pim::edit::civil_text(seconds))
}

/// The first request of a free/busy lookup: the user's own addresses ask
/// for the current principal directly; any other is looked up with
/// `Principal/query` by email (answered by [`found_principals`]). A refused
/// query (a closed directory) or no match leaves that address not
/// available.
fn availability_calls(
    account: &str,
    me: Option<&str>,
    addresses: &[String],
    own: &[String],
    from: i64,
    until: i64,
) -> Vec<AvailabilityCall> {
    let (start, end) = (utc_text(from), utc_text(until));
    let mut calls: Vec<AvailabilityCall> = Vec::new();
    for (i, address) in addresses.iter().enumerate() {
        let mine = own.iter().any(|o| o.eq_ignore_ascii_case(address));
        match (mine, me) {
            (true, Some(me)) => calls.push((
                "Principal/getAvailability",
                json!({
                    "accountId": account, "id": me,
                    "utcStart": start, "utcEnd": end, "showDetails": false,
                }),
                Some(i),
            )),
            _ => calls.push((
                "Principal/query",
                json!({ "accountId": account, "filter": { "email": address }, "limit": 1 }),
                Some(i),
            )),
        }
    }
    calls
}

/// The address index and principal id of every query that found one.
fn found_principals(calls: &[AvailabilityCall], results: &[MethodResult]) -> Vec<(usize, String)> {
    calls
        .iter()
        .zip(results)
        .filter_map(|((name, _, i), result)| {
            if *name != "Principal/query" {
                return None;
            }
            let id = result.as_ref().ok()?.get("ids")?.get(0)?.as_str()?;
            Some(((*i)?, id.to_owned()))
        })
        .collect()
}

/// The second request: `Principal/getAvailability` for each principal found.
fn availability_by_id(
    account: &str,
    found: &[(usize, String)],
    from: i64,
    until: i64,
) -> Vec<AvailabilityCall> {
    let (start, end) = (utc_text(from), utc_text(until));
    found
        .iter()
        .map(|(i, id)| {
            (
                "Principal/getAvailability",
                json!({
                    "accountId": account, "id": id,
                    "utcStart": start, "utcEnd": end, "showDetails": false,
                }),
                Some(*i),
            )
        })
        .collect()
}

fn read_availability(
    count: usize,
    calls: &[AvailabilityCall],
    results: &[MethodResult],
) -> Vec<Availability> {
    let mut out = vec![Availability::NotAvailable; count];
    for ((name, _, answers), result) in calls.iter().zip(results) {
        let (Some(i), Ok(value)) = (answers, result) else {
            continue;
        };
        if *name != "Principal/getAvailability" {
            continue;
        }
        let Some(list) = value.get("list").and_then(Value::as_array) else {
            continue;
        };
        let periods = list
            .iter()
            .filter_map(|p| {
                let at = |key: &str| {
                    p.get(key)
                        .and_then(Value::as_str)
                        .and_then(nomailer_core::pim::edit::civil_seconds)
                };
                Some(BusyPeriod {
                    start: at("utcStart")?,
                    end: at("utcEnd")?,
                    status: BusyStatus::parse(
                        p.get("busyStatus").and_then(Value::as_str).unwrap_or(""),
                    ),
                })
            })
            .collect();
        if let Some(slot) = out.get_mut(*i) {
            *slot = Availability::Busy(periods);
        }
    }
    out
}
