//! Calendar functions for the web bridge: the desktop calendar commands
//! (`apps/desktop/src/calendar.rs`) without Tauri. Queries read the in-memory
//! store (invariant 1); changes are queued by the core (invariant 2) and the
//! queue runner is started.

use nomailer_core::backend::pim::{Availability, BusyPeriod, PimKind};
use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::pim::attach;
use nomailer_core::pim::edit::{self, Choice, EventChanges, EventFields, Repeat};
use nomailer_core::pim::event::{self, ParticipationStatus, ViewerZone};
use nomailer_core::pim::ops::{self, PimError};
use nomailer_core::pim::schedule::{self, AttendeeInput};
use nomailer_core::pim::{
    Collection, CollectionId, ObjectId, PimStore, StoredObject, invite, itip,
};
use nomailer_core::shell::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::app::{App, store_error};
use crate::shell::{BrowserClock, BrowserRandom};

/// Earliest and latest instants a query may ask for, in seconds; the core
/// walks zone data up to the year of the end.
const EARLIEST: i64 = -2_208_988_800; // 1900
const LATEST: i64 = 7_258_118_400; // 2200

fn pim_error(e: &PimError) -> String {
    match e {
        PimError::Store(e) => store_error(e),
        PimError::NotFound => {
            "The event no longer exists. It may have been deleted on another device.".into()
        }
        PimError::ReadOnly => "This calendar cannot be changed. Choose another calendar.".into(),
        PimError::Invalid(why) => format!("The event cannot be saved: {why}."),
    }
}

fn edit_error(e: &edit::EditError) -> String {
    format!("The event cannot be saved: {e}.")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDto {
    id: i64,
    name: String,
    is_default: bool,
    is_visible: bool,
    may_write: bool,
    may_delete: bool,
    /// `#rrggbb`: the colour the user chose if the server has not confirmed
    /// it yet, else the server's.
    color: Option<String>,
    /// The colour is waiting to be sent to the server.
    color_pending: bool,
    /// The account's server sends meeting invitations for calendar writes.
    can_schedule: bool,
    /// The user may share the calendar (cards p4-16, p4-17).
    can_share: bool,
}

impl From<Collection> for CalendarDto {
    fn from(c: Collection) -> Self {
        Self {
            color: c.effective_color().map(str::to_owned),
            color_pending: c.pending_color.is_some(),
            id: c.id.0,
            name: c.name,
            is_default: c.is_default,
            is_visible: c.is_visible,
            may_write: c.may_write,
            may_delete: c.may_delete,
            can_schedule: false,
            can_share: c.may_share,
        }
    }
}

/// The account's calendars, by sort order and name.
pub fn list_calendars(app: &App, account_id: i64) -> Result<Vec<CalendarDto>, String> {
    let list = app
        .store
        .collections(AccountId(account_id), PimKind::Calendar)
        .map_err(|e| store_error(&e))?;
    let can_schedule = app.can_schedule(AccountId(account_id));
    Ok(list
        .into_iter()
        .map(|c| CalendarDto {
            can_schedule,
            ..c.into()
        })
        .collect())
}

/// Sets a calendar's colour, `#rrggbb`. It shows at once and is sent to the
/// server through the operation queue.
pub fn set_calendar_color(app: &App, calendar_id: i64, color: String) -> Result<(), String> {
    ops::set_collection_color(&app.store, &BrowserClock, CollectionId(calendar_id), &color)
        .map_err(|e| match e {
            PimError::Invalid(why) => format!("The colour cannot be used: {why}."),
            PimError::ReadOnly => "This calendar cannot be changed.".into(),
            other => pim_error(&other),
        })?;
    crate::app::run_queue(&crate::app::app());
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OccurrenceDto {
    event_id: i64,
    /// `None` for an event that does not repeat.
    recurrence_id: Option<String>,
    /// Milliseconds since the Unix epoch.
    start: i64,
    end: i64,
    all_day: bool,
    title: String,
    location: Option<String>,
    calendar_ids: Vec<i64>,
    recurring: bool,
    /// The user's own participation status, when the user is a participant.
    my_status: Option<String>,
    /// `confirmed`, `tentative` or `cancelled`.
    status: Option<String>,
    /// Waiting to be sent to the server.
    pending: bool,
    /// Category names, sorted (card p4-23).
    categories: Vec<String>,
    /// `free`, `tentative` or `busy` (card p4-21).
    show_as: &'static str,
    /// `privacy` is private or secret (card p4-21).
    private: bool,
    /// Shown as "Private appointment": a private event in another user's
    /// shared calendar (card p4-21).
    masked: bool,
}

/// True when the account is another user's shared account, whose private
/// events are masked (card p4-21).
fn masks_private(app: &App, account: AccountId) -> bool {
    matches!(app.store.account(account), Ok(Some(a)) if a.parent.is_some())
}

fn my_addresses(app: &App, account: AccountId) -> Vec<String> {
    let mut list: Vec<String> = app
        .store
        .identities(account)
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.email)
        .collect();
    if let Ok(Some(a)) = app.store.account(account) {
        list.push(a.username);
    }
    list
}

fn my_status(view: &event::EventView, me: &[String]) -> Option<String> {
    view.participants
        .iter()
        .find(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| me.iter().any(|m| m.eq_ignore_ascii_case(e)))
        })
        .map(|p| p.status.as_str().to_owned())
}

/// The occurrences that overlap `[from, until)` (seconds since the Unix
/// epoch), with floating and all-day events placed on `zone`, an IANA name.
pub fn list_occurrences(
    app: &App,
    account_id: i64,
    from: i64,
    until: i64,
    zone: String,
) -> Result<Vec<OccurrenceDto>, String> {
    let account = AccountId(account_id);
    let (from, until) = (from.clamp(EARLIEST, LATEST), until.clamp(EARLIEST, LATEST));
    let viewer = ViewerZone::named(&zone, event::year_of(until).saturating_add(1));
    let me = my_addresses(app, account);
    let mask = masks_private(app, account);
    let objects = app
        .store
        .events_in_range(account, from, until)
        .map_err(|e| store_error(&e))?;
    let mut out = Vec::new();
    for object in objects {
        let body = object.effective();
        // An event the core cannot read is skipped, as in `pim::occurrences`.
        let Ok(list) = event::occurrences_of(object.id, &body, from, until, &viewer) else {
            continue;
        };
        for mut o in list {
            let private = o.view.is_private();
            let masked = mask && private;
            if masked {
                o.view = event::masked(o.view);
            }
            out.push(OccurrenceDto {
                show_as: o.view.show_as().as_str(),
                private,
                masked,
                event_id: object.id.0,
                recurring: o.instance.recurrence_id.is_some(),
                recurrence_id: o.instance.recurrence_id,
                start: o.instance.start.saturating_mul(1000),
                end: o.instance.end.saturating_mul(1000),
                all_day: o.instance.all_day,
                my_status: my_status(&o.view, &me),
                title: o.view.title,
                location: o.view.locations.into_iter().next(),
                calendar_ids: object.collections.iter().map(|c| c.0).collect(),
                status: o.view.status,
                categories: o.view.categories,
                pending: !object.patch.is_empty() || object.remote_id.is_none(),
            });
        }
    }
    out.sort_by_key(|o| (o.start, o.end, o.event_id));
    Ok(out)
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RepeatDto {
    frequency: String,
    interval: u32,
    by_day: Vec<String>,
    until: Option<String>,
    count: Option<u32>,
}

impl From<Repeat> for RepeatDto {
    fn from(r: Repeat) -> Self {
        Self {
            frequency: r.frequency,
            interval: r.interval,
            by_day: r.by_day,
            until: r.until,
            count: r.count,
        }
    }
}

impl From<RepeatDto> for Repeat {
    fn from(r: RepeatDto) -> Self {
        Self {
            frequency: r.frequency,
            interval: r.interval.max(1),
            by_day: r.by_day,
            until: r.until,
            count: r.count,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantDto {
    name: Option<String>,
    email: Option<String>,
    roles: Vec<String>,
    status: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttendeeDto {
    email: String,
    name: Option<String>,
    status: String,
    /// `optional` when the attendee's role says so, else `required`.
    role: String,
    /// `individual`, or `location` and `resource` for a room or resource
    /// (card p4-21).
    kind: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDto {
    event_id: i64,
    recurrence_id: Option<String>,
    calendar_ids: Vec<i64>,
    title: String,
    description: Option<String>,
    location: Option<String>,
    start: String,
    end: String,
    time_zone: Option<String>,
    all_day: bool,
    /// The series repeats; `recurrence_id` names the occurrence opened.
    recurring: bool,
    repeat: Option<RepeatDto>,
    repeat_custom: bool,
    reminder_minutes: Option<i64>,
    categories: Vec<String>,
    participants: Vec<ParticipantDto>,
    organizer: Option<String>,
    my_status: Option<String>,
    may_write: bool,
    may_delete: bool,
    /// The attendees the editor shows (not the organizer, not resources).
    attendees: Vec<AttendeeDto>,
    /// The user organizes the event (or it has no other participant).
    is_organizer: bool,
    /// Saving may send invitations, updates and cancellations: the user
    /// organizes it and the server sends scheduling messages.
    can_notify: bool,
    /// `free`, `tentative` or `busy` (card p4-21).
    show_as: &'static str,
    /// `privacy` is private or secret (card p4-21).
    private: bool,
    /// A private event in another user's shared calendar: only its time is
    /// shown, read-only (card p4-21).
    masked: bool,
    /// Files attached to the series (card p4-22).
    attachments: Vec<EventAttachmentDto>,
    /// The account can hold event attachments.
    can_attach: bool,
    /// The largest file the editor attaches, in bytes.
    max_attachment: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventAttachmentDto {
    key: String,
    name: String,
    content_type: String,
    size: Option<u64>,
    /// Waits for upload.
    pending: bool,
}

impl From<attach::EventAttachment> for EventAttachmentDto {
    fn from(a: attach::EventAttachment) -> Self {
        Self {
            pending: a.local.is_some(),
            key: a.key,
            name: a.name,
            content_type: a.content_type,
            size: a.size,
        }
    }
}

/// The largest attachment for an account: the core's limit, or the
/// server's attachment limit when it is lower (card p4-22).
fn attachment_limit(app: &App, account: AccountId) -> u64 {
    app.attachment_limit
        .borrow()
        .get(&account.0)
        .map_or(attach::MAX_ATTACHMENT_BYTES, |m| {
            (*m).min(attach::MAX_ATTACHMENT_BYTES)
        })
}

fn live(app: &App, id: i64) -> Result<StoredObject, String> {
    match app
        .store
        .object(ObjectId(id))
        .map_err(|e| store_error(&e))?
    {
        Some(o) if !o.deleted && o.kind == PimKind::Calendar => Ok(o),
        _ => Err(pim_error(&PimError::NotFound)),
    }
}

fn permissions(app: &App, object: &StoredObject) -> (bool, bool) {
    let known = app
        .store
        .collections(object.account, PimKind::Calendar)
        .unwrap_or_default();
    let mine: Vec<&Collection> = known
        .iter()
        .filter(|c| object.collections.contains(&c.id))
        .collect();
    (
        mine.iter().all(|c| c.may_write),
        mine.iter().all(|c| c.may_delete),
    )
}

/// An event for the popover and the editor: the series, or the occurrence
/// `recurrence_id` with its override applied.
pub fn load_event(
    app: &App,
    event_id: i64,
    recurrence_id: Option<String>,
) -> Result<EventDto, String> {
    let object = live(app, event_id)?;
    let series = object.effective();
    let recurring = event::is_recurring(&series);
    let body = match (&recurrence_id, recurring) {
        (Some(id), true) => event::occurrence_body(&series, id),
        _ => series.clone(),
    };
    let EventFields {
        title,
        description,
        location,
        start,
        end,
        time_zone,
        all_day,
        repeat: _,
        repeat_custom: _,
        reminder_minutes,
        categories,
        show_as,
        private,
    } = edit::fields(&body);
    // The repeat pattern is the series'.
    let series_fields = edit::fields(&series);
    let view = event::view(&body);
    let me = my_addresses(app, object.account);
    let (may_write, may_delete) = permissions(app, &object);
    let is_organizer = schedule::is_organizer(&series, &me);
    let attendees = schedule::attendees(&series)
        .into_iter()
        .filter_map(|p| {
            Some(AttendeeDto {
                kind: p.kind.clone().unwrap_or_else(|| "individual".into()),
                role: if p.roles.iter().any(|r| r == "optional") {
                    "optional".into()
                } else {
                    "required".into()
                },
                status: p.status.as_str().to_owned(),
                name: p.name,
                email: p.email?,
            })
        })
        .collect();
    let masked = private && masks_private(app, object.account);
    let dto = EventDto {
        attachments: attach::list(&series).into_iter().map(Into::into).collect(),
        can_attach: may_write,
        max_attachment: attachment_limit(app, object.account),
        show_as: show_as.as_str(),
        private,
        masked,
        attendees,
        is_organizer,
        can_notify: is_organizer && may_write && app.can_schedule(object.account),
        event_id,
        recurrence_id: recurrence_id.filter(|_| recurring),
        calendar_ids: object.collections.iter().map(|c| c.0).collect(),
        title,
        description,
        location,
        start,
        end,
        time_zone,
        all_day,
        recurring,
        repeat: series_fields.repeat.map(Into::into),
        repeat_custom: series_fields.repeat_custom,
        reminder_minutes,
        categories,
        my_status: my_status(&view, &me),
        participants: view
            .participants
            .into_iter()
            .map(|p| ParticipantDto {
                status: p.status.as_str().to_owned(),
                name: p.name,
                email: p.email,
                roles: p.roles,
            })
            .collect(),
        organizer: view.organizer,
        may_write,
        may_delete,
    };
    Ok(if masked { masked_event(dto) } else { dto })
}

/// `dto` as another user's shared calendar shows a private event: its
/// time only, read-only (card p4-21).
fn masked_event(dto: EventDto) -> EventDto {
    EventDto {
        title: event::PRIVATE_TITLE.to_owned(),
        description: None,
        location: None,
        categories: Vec::new(),
        participants: Vec::new(),
        attendees: Vec::new(),
        organizer: None,
        reminder_minutes: None,
        may_write: false,
        may_delete: false,
        can_notify: false,
        is_organizer: false,
        attachments: Vec::new(),
        can_attach: false,
        ..dto
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInput {
    title: String,
    description: Option<String>,
    location: Option<String>,
    start: String,
    end: String,
    time_zone: Option<String>,
    all_day: bool,
    /// When false, the series keeps its repeat pattern.
    repeat_changed: bool,
    repeat: Option<RepeatDto>,
    /// When false, the event keeps its reminders.
    reminder_changed: bool,
    reminder_minutes: Option<i64>,
    /// The attendees other than the organizer; `None` keeps them.
    #[serde(default)]
    attendees: Option<Vec<AttendeeInputDto>>,
    /// The category names; `None` keeps them (card p4-23).
    #[serde(default)]
    categories: Option<Vec<String>>,
    /// `free`, `tentative` or `busy`; `None` keeps it (card p4-21).
    #[serde(default)]
    show_as: Option<String>,
    /// `None` keeps it (card p4-21).
    #[serde(default)]
    private: Option<bool>,
    /// The attachments; `None` keeps them (card p4-22).
    #[serde(default)]
    attachments: Option<AttachmentsInputDto>,
}

/// The editor's attachments: the keys of those kept and the new files.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentsInputDto {
    #[serde(default)]
    keep: Vec<String>,
    #[serde(default)]
    add: Vec<NewFileDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFileDto {
    name: String,
    content_type: String,
    /// The file's bytes in base64.
    data_base64: String,
}

/// Keeps the editor's new files in the store, for the queue to upload.
fn store_files(
    app: &App,
    account: AccountId,
    input: Option<AttachmentsInputDto>,
) -> Result<Option<attach::StoredFiles>, String> {
    use nomailer_core::shell::Clock;
    let Some(input) = input else {
        return Ok(None);
    };
    let add = input
        .add
        .into_iter()
        .map(|f| {
            nomailer_core::mime::base64_decode(&f.data_base64)
                .map(|data| attach::NewFile {
                    name: f.name,
                    content_type: f.content_type,
                    data,
                })
                .ok_or_else(|| "A file could not be read. Attach it again.".to_owned())
        })
        .collect::<Result<_, _>>()?;
    attach::store_files(
        &app.store,
        account,
        attachment_limit(app, account),
        attach::FilesInput {
            keep: input.keep,
            add,
        },
        BrowserClock.now_unix_millis(),
    )
    .map(Some)
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AttendeeInputDto {
    email: String,
    name: Option<String>,
    /// `location` or `resource` for a room or resource (card p4-21).
    #[serde(default)]
    kind: Option<String>,
}

impl From<AttendeeInputDto> for AttendeeInput {
    fn from(a: AttendeeInputDto) -> Self {
        Self {
            email: a.email,
            name: a.name,
            kind: a.kind,
        }
    }
}

impl EventInput {
    /// The editor's fields, its attendee list and its attachments, apart.
    fn split(
        mut self,
    ) -> (
        EventChanges,
        Option<Vec<AttendeeInput>>,
        Option<AttachmentsInputDto>,
    ) {
        let attendees = self
            .attendees
            .take()
            .map(|list| list.into_iter().map(Into::into).collect());
        let files = self.attachments.take();
        (self.into(), attendees, files)
    }
}

impl From<EventInput> for EventChanges {
    fn from(i: EventInput) -> Self {
        Self {
            title: i.title,
            description: i.description,
            location: i.location,
            start: i.start,
            end: i.end,
            time_zone: i.time_zone,
            all_day: i.all_day,
            repeat: if i.repeat_changed {
                Choice::Set(i.repeat.map(Into::into))
            } else {
                Choice::Keep
            },
            reminder_minutes: if i.reminder_changed {
                Choice::Set(i.reminder_minutes)
            } else {
                Choice::Keep
            },
            categories: i.categories,
            show_as: i.show_as.as_deref().map(event::ShowAs::parse),
            private: i.private,
        }
    }
}

/// Which events of a series a change applies to.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// The whole series, or a single event.
    Series,
    /// Only the occurrence named by its recurrence id.
    Occurrence,
    /// The occurrence and every later one.
    Following,
}

fn done(_app: &App, result: Result<(), PimError>) -> Result<(), String> {
    result.map_err(|e| pim_error(&e))?;
    crate::app::run_queue(&crate::app::app());
    Ok(())
}

/// The user as the organizer of a new meeting: the default sending
/// identity, else the account name.
fn organizer_me(app: &App, account: AccountId) -> Result<AttendeeInput, String> {
    if let Some(i) = app
        .store
        .identities(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .next()
    {
        return Ok(AttendeeInput {
            email: i.email,
            name: i.name,
            kind: None,
        });
    }
    let a = app
        .store
        .account(account)
        .map_err(|e| store_error(&e))?
        .ok_or("The account no longer exists.")?;
    Ok(AttendeeInput {
        email: a.username,
        name: None,
        kind: None,
    })
}

/// `body` with the editor's attendees, when it changed them. Only the
/// organizer may.
fn with_attendees(
    app: &App,
    account: AccountId,
    body: Map<String, Value>,
    attendees: Option<&[AttendeeInput]>,
) -> Result<Map<String, Value>, String> {
    let Some(list) = attendees else {
        return Ok(body);
    };
    if !schedule::is_organizer(&body, &my_addresses(app, account)) {
        return Err("Only the organizer can change who is invited to this meeting.".into());
    }
    Ok(schedule::with_attendees(
        &body,
        list,
        &organizer_me(app, account)?,
    ))
}

/// Whether a write to `body` should notify its attendees: the user asked
/// to, organizes the meeting, and the server sends scheduling messages.
fn check_notify(
    app: &App,
    account: AccountId,
    body: &Map<String, Value>,
    asked: Option<bool>,
) -> Result<bool, String> {
    if asked != Some(true) {
        return Ok(false);
    }
    if !schedule::is_organizer(body, &my_addresses(app, account)) {
        return Err(
            "Only the organizer can send updates for this meeting. Save it without sending.".into(),
        );
    }
    if !app.can_schedule(account) {
        return Err(
            "This server does not send meeting invitations. Save the event without sending.".into(),
        );
    }
    // The server sends nothing to an event without attendees; one whose
    // last attendee was just removed still sends that attendee a
    // cancellation.
    Ok(true)
}

/// Creates an event in a calendar and queues it. With `notify`, the server
/// sends the invitations when the queue creates it.
pub fn create_event(
    app: &App,
    account_id: i64,
    calendar_id: i64,
    fields: EventInput,
    notify: Option<bool>,
) -> Result<i64, String> {
    let account = AccountId(account_id);
    let (changes, attendees, files) = fields.split();
    let body = edit::new_event(&changes).map_err(|e| edit_error(&e))?;
    let body = with_attendees(app, account, body, attendees.as_deref())?;
    let notify = check_notify(app, account, &body, notify)?;
    let files = store_files(app, account, files)?;
    let body = attach::with_files(body, files.as_ref());
    let id = match ops::create_object_notify(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        account,
        PimKind::Calendar,
        &[CollectionId(calendar_id)],
        body,
        notify,
    ) {
        Ok(id) => id,
        Err(e) => {
            if let Some(f) = &files {
                attach::drop_files(&app.store, f);
            }
            return Err(pim_error(&e));
        }
    };
    crate::app::run_queue(&crate::app::app());
    Ok(id.0)
}

fn needs_occurrence(recurrence_id: Option<&String>) -> Result<&str, String> {
    recurrence_id
        .map(String::as_str)
        .ok_or_else(|| "Choose the event in the calendar first, then try again.".to_owned())
}

/// Saves the editor's changes to the series, one occurrence, or the
/// occurrence and the later ones, and to the calendar the event is in. A
/// changed attendee list applies to the whole series (or, for "this and
/// following", to the new series). With `notify`, the server sends the
/// update (and cancellations to removed attendees).
pub fn update_event(
    app: &App,
    event_id: i64,
    recurrence_id: Option<String>,
    scope: Scope,
    fields: EventInput,
    calendar_id: Option<i64>,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(app, event_id)?;
    let (changes, attendees, files) = fields.split();
    let files = store_files(app, object.account, files)?;
    let result = update_inner(
        app,
        &object,
        recurrence_id,
        scope,
        changes,
        attendees,
        files.as_ref(),
        calendar_id,
        notify,
    );
    if let (Err(_), Some(f)) = (&result, &files) {
        attach::drop_files(&app.store, f);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn update_inner(
    app: &App,
    object: &StoredObject,
    recurrence_id: Option<String>,
    scope: Scope,
    changes: EventChanges,
    attendees: Option<Vec<AttendeeInput>>,
    files: Option<&attach::StoredFiles>,
    calendar_id: Option<i64>,
    notify: Option<bool>,
) -> Result<(), String> {
    let series = object.effective();
    let attendees = attendees.as_deref();
    let account = object.account;
    let scope = if event::is_recurring(&series) {
        scope
    } else {
        Scope::Series
    };
    let clock = BrowserClock;
    let target = calendar_id.map(CollectionId);
    match scope {
        Scope::Series => {
            let body = edit::apply_to_series(&series, &changes).map_err(|e| edit_error(&e))?;
            let body = attach::with_files(body, files);
            let body = with_attendees(app, account, body, attendees)?;
            let notify = check_notify(app, account, &body, notify)?;
            ops::edit_object_notify(&app.store, &clock, object.id, body, notify)
                .map_err(|e| pim_error(&e))?;
            if let Some(c) = target.filter(|c| object.collections != [*c]) {
                ops::set_collections(&app.store, &clock, object.id, &[c])
                    .map_err(|e| pim_error(&e))?;
            }
        }
        Scope::Occurrence => {
            let id = needs_occurrence(recurrence_id.as_ref())?;
            let body =
                edit::apply_to_occurrence(&series, id, &changes).map_err(|e| edit_error(&e))?;
            // Attachments belong to the series (card p4-22).
            let body = attach::with_files(body, files);
            let body = with_attendees(app, account, body, attendees)?;
            let notify = check_notify(app, account, &body, notify)?;
            ops::edit_object_notify(&app.store, &clock, object.id, body, notify)
                .map_err(|e| pim_error(&e))?;
        }
        Scope::Following => {
            let id = needs_occurrence(recurrence_id.as_ref())?;
            let (first, second) = edit::split(&series, id, &changes).map_err(|e| edit_error(&e))?;
            let second = attach::with_files(second, files);
            let second = with_attendees(app, account, second, attendees)?;
            let notify_second = check_notify(app, account, &second, notify)?;
            let notify_first = check_notify(app, account, &series, notify)?;
            let collections = target.map_or_else(|| object.collections.clone(), |c| vec![c]);
            // The new series first: if it is refused, the old one is untouched.
            ops::create_object_notify(
                &app.store,
                &BrowserRandom,
                &clock,
                object.account,
                PimKind::Calendar,
                &collections,
                second,
                notify_second,
            )
            .map_err(|e| pim_error(&e))?;
            match first {
                Some(body) => {
                    ops::edit_object_notify(&app.store, &clock, object.id, body, notify_first)
                }
                None => ops::delete_object_notify(&app.store, &clock, object.id, notify_first),
            }
            .map_err(|e| pim_error(&e))?;
        }
    }
    done(app, Ok(()))
}

/// Moves an event by `delta_seconds` (dragged in a view). An occurrence of
/// a series moves alone, as when it is dragged in Outlook. With `notify`,
/// the server sends the update to the attendees.
pub fn move_event(
    app: &App,
    event_id: i64,
    recurrence_id: Option<String>,
    delta_seconds: i64,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(app, event_id)?;
    let series = object.effective();
    let body = match recurrence_id.filter(|_| event::is_recurring(&series)) {
        Some(id) => {
            let fields = edit::fields(&event::occurrence_body(&series, &id));
            edit::apply_to_occurrence(&series, &id, &edit::moved(&fields, delta_seconds))
                .map_err(|e| edit_error(&e))?
        }
        None => edit::shift(&series, delta_seconds),
    };
    let notify = check_notify(app, object.account, &series, notify)?;
    done(
        app,
        ops::edit_object_notify(&app.store, &BrowserClock, object.id, body, notify),
    )
}

/// Deletes the series, one occurrence, or the occurrence and the later
/// ones. With `notify` (Cancel meeting), the server sends the cancellation
/// to the attendees.
pub fn delete_event(
    app: &App,
    event_id: i64,
    recurrence_id: Option<String>,
    scope: Scope,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(app, event_id)?;
    let series = object.effective();
    let clock = BrowserClock;
    let notify = check_notify(app, object.account, &series, notify)?;
    let scope = if event::is_recurring(&series) {
        scope
    } else {
        Scope::Series
    };
    let result = match scope {
        Scope::Series => ops::delete_object_notify(&app.store, &clock, object.id, notify),
        Scope::Occurrence => {
            let id = needs_occurrence(recurrence_id.as_ref())?;
            ops::edit_object_notify(
                &app.store,
                &clock,
                object.id,
                edit::exclude_occurrence(&series, id),
                notify,
            )
        }
        Scope::Following => {
            let id = needs_occurrence(recurrence_id.as_ref())?;
            match edit::end_before(&series, id).map_err(|e| edit_error(&e))? {
                Some(body) => ops::edit_object_notify(&app.store, &clock, object.id, body, notify),
                None => ops::delete_object_notify(&app.store, &clock, object.id, notify),
            }
        }
    };
    done(app, result)
}

// ---- invitations --------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitationDto {
    /// `REQUEST`, `CANCEL`, …
    method: String,
    title: String,
    /// Milliseconds since the Unix epoch, of the first occurrence.
    start: Option<i64>,
    end: Option<i64>,
    all_day: bool,
    recurring: bool,
    location: Option<String>,
    organizer: Option<String>,
    attendees: usize,
    /// The user is a participant and may answer.
    can_respond: bool,
    /// The stored event with the same uid, if any.
    event_id: Option<i64>,
    /// The user's status in the stored event, else in the invitation.
    my_status: Option<String>,
    /// How the message compares with the stored event (card ux-84):
    /// `newer`, `same` or `older`; as the desktop shell.
    freshness: Option<&'static str>,
    /// The visible fields that differ from the stored event.
    changes: Vec<&'static str>,
    /// The stored version the message was compared with.
    previous: Option<VersionDto>,
    /// The occurrence a message about one occurrence of a series names.
    recurrence_id: Option<String>,
    /// The message's `SEQUENCE`: above 0, the organizer changed the
    /// meeting since the first invitation.
    sequence: u64,
    /// The meeting's `uid`, to find a refused answer to it (card ux-87).
    uid: Option<String>,
}

/// A version of a meeting as the invitation card shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    start: Option<i64>,
    end: Option<i64>,
    all_day: bool,
    recurring: bool,
    location: Option<String>,
    title: String,
    first_recurrence_id: Option<String>,
}

fn version_of(body: &Map<String, Value>, viewer: &ViewerZone) -> VersionDto {
    let view = event::view(body);
    let first = event::Series::read(body, 2200)
        .ok()
        .and_then(|s| s.instances(EARLIEST, LATEST, viewer).into_iter().next());
    VersionDto {
        start: first.as_ref().map(|i| i.start.saturating_mul(1000)),
        end: first.as_ref().map(|i| i.end.saturating_mul(1000)),
        all_day: view.all_day,
        recurring: view.recurring,
        location: view.locations.first().cloned(),
        title: view.title,
        first_recurrence_id: first.and_then(|i| i.recurrence_id),
    }
}

fn stored_by_uid(app: &App, account: AccountId, uid: &str) -> Option<StoredObject> {
    app.store
        .objects_by_uid(account, PimKind::Calendar, &[uid.to_owned()])
        .ok()?
        .into_iter()
        .find(|o| !o.deleted)
}

struct Received {
    account: AccountId,
    invitation: invite::Invitation,
    me: Vec<String>,
}

/// The invitation in a stored message. Reads only the store: the body is
/// there once the message has been opened.
fn received(app: &App, email_id: i64) -> Result<Option<Received>, String> {
    let email = EmailId(email_id);
    let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? else {
        return Ok(None);
    };
    let Some(locator) = app
        .store
        .email_locator(email)
        .map_err(|e| store_error(&e))?
    else {
        return Ok(None);
    };
    Ok(invite::find(&raw).map(|invitation| Received {
        account: locator.account,
        me: my_addresses(app, locator.account),
        invitation,
    }))
}

/// The meeting invitation in a message, or `None` when it has none. Nothing
/// is written (invariant 7).
pub fn load_invitation(
    app: &App,
    email_id: i64,
    zone: String,
) -> Result<Option<InvitationDto>, String> {
    let Some(r) = received(app, email_id)? else {
        return Ok(None);
    };
    let view = &r.invitation.view;
    let viewer = ViewerZone::named(&zone, 2200);
    let first = event::Series::read(&r.invitation.body, 2200)
        .ok()
        .and_then(|s| s.instances(EARLIEST, LATEST, &viewer).into_iter().next());
    let stored = view
        .uid
        .as_deref()
        .and_then(|uid| stored_by_uid(app, r.account, uid));
    let mine = edit::my_participant(&r.invitation.body, &r.me);
    let writable = app
        .store
        .collections(r.account, PimKind::Calendar)
        .unwrap_or_default()
        .iter()
        .any(|c| c.may_write);
    let my_status = stored
        .as_ref()
        .and_then(|o| my_status(&event::view(&o.effective()), &r.me))
        .or_else(|| my_status(view, &r.me));
    let recurrence_id = invite::recurrence_id(&r.invitation).map(str::to_owned);
    let comparison = stored.as_ref().and_then(|o| {
        let body = o.effective();
        invite::may_touch(&body, &r.invitation, &r.me).ok()?;
        (recurrence_id.is_none() || r.invitation.method == "CANCEL")
            .then(|| invite::compare(&body, &r.invitation))
    });
    Ok(Some(InvitationDto {
        method: r.invitation.method.clone(),
        title: view.title.clone(),
        start: first.as_ref().map(|i| i.start.saturating_mul(1000)),
        end: first.as_ref().map(|i| i.end.saturating_mul(1000)),
        all_day: view.all_day,
        recurring: view.recurring,
        location: view.locations.first().cloned(),
        organizer: view.organizer.clone(),
        attendees: view.participants.iter().filter(|p| p.is_attendee()).count(),
        can_respond: r.invitation.method == "REQUEST" && mine.is_some() && writable,
        event_id: stored.map(|o| o.id.0),
        my_status,
        freshness: comparison.as_ref().map(|c| c.freshness.as_str()),
        changes: comparison
            .as_ref()
            .map(|c| c.changes.iter().map(|f| f.as_str()).collect())
            .unwrap_or_default(),
        previous: comparison.map(|c| version_of(&c.previous, &viewer)),
        recurrence_id,
        sequence: r
            .invitation
            .body
            .get("sequence")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        uid: view.uid.clone(),
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RespondDto {
    /// A reply to the organizer was queued (sent at once when online).
    reply_queued: bool,
}

fn itip_error(e: &itip::ItipError) -> String {
    match e {
        itip::ItipError::Invalid(why) => format!("The answer cannot be sent: {why}."),
        itip::ItipError::Queue(e) => crate::app::queue_error(e),
    }
}

/// The user's entry in the invitation, as the reply's attendee.
fn me_in(r: &Received) -> Option<itip::Attendee> {
    let key = edit::my_participant(&r.invitation.body, &r.me)?;
    let p = r
        .invitation
        .view
        .participants
        .iter()
        .find(|p| p.key == key)?;
    Some(itip::Attendee {
        email: p.email.clone()?,
        name: p.name.clone(),
    })
}

/// Queues the iMIP reply to the organizer when the invitation has one who
/// is not the user. Returns whether one was queued.
fn queue_reply(app: &App, r: &Received, answer: &itip::Answer) -> Result<bool, String> {
    let Some(organizer) = r.invitation.view.organizer.as_deref() else {
        return Ok(false);
    };
    if r.me.iter().any(|m| m.eq_ignore_ascii_case(organizer)) {
        return Ok(false);
    }
    let me = me_in(r).ok_or("You are not on the list of people invited.")?;
    itip::queue(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        r.account,
        &r.invitation.body,
        &me,
        answer,
    )
    .map_err(|e| itip_error(&e))?;
    crate::app::run_queue(&crate::app::app());
    Ok(true)
}

/// Writes an organizer's update of the whole series into the stored copy
/// `o` (card ux-84), as the desktop shell: one queued edit without
/// `notify`; the caller decides whether a reply goes out.
fn apply_update(
    app: &App,
    r: &Received,
    o: &StoredObject,
    status: &ParticipationStatus,
) -> Result<(), String> {
    let key = edit::my_participant(&r.invitation.body, &r.me)
        .ok_or("You are not on the list of people invited, so NoMailer cannot answer for you.")?;
    let body = invite::applied(&o.effective(), &r.invitation, &key, status)
        .ok_or("You are not on the list of people invited.")?;
    done(app, ops::edit_object(&app.store, &BrowserClock, o.id, body))
}

/// Answers an invitation, as the desktop shell's `respond_invitation`:
/// `accepted`, `tentative`, `declined`, `update` (apply an organizer's
/// update and keep the answer) or `remove` (a cancelled meeting, or its one
/// cancelled occurrence). A reply goes to the organizer only when the
/// answer changes (card ux-84).
pub fn respond_invitation(
    app: &App,
    email_id: i64,
    response: String,
) -> Result<RespondDto, String> {
    let r = received(app, email_id)?
        .ok_or("This message has no invitation, or it is not downloaded yet.")?;
    let uid = r
        .invitation
        .view
        .uid
        .clone()
        .ok_or("The invitation has no identifier and cannot be added.")?;
    let stored = stored_by_uid(app, r.account, &uid);
    if let Some(o) = &stored {
        invite::may_change(&o.effective(), &r.invitation, &r.me)
            .map_err(|why| format!("The meeting in your calendar was not changed: {why}."))?;
    }
    let whole_series = invite::recurrence_id(&r.invitation).is_none();
    // A message about one occurrence of a series in the calendar would
    // replace or delete the whole series; only its cancellation is applied
    // on its own (as an exclusion).
    if !whole_series
        && response.as_str() != "remove"
        && stored
            .as_ref()
            .is_some_and(|o| event::is_recurring(&o.effective()))
    {
        return Err("This message is about one occurrence of a repeating meeting in your calendar, which NoMailer cannot answer on its own yet. Answer the meeting from Calendar.".into());
    }
    let clock = BrowserClock;
    let nothing_sent = RespondDto {
        reply_queued: false,
    };
    let status = match response.as_str() {
        "accepted" => ParticipationStatus::Accepted,
        "tentative" => ParticipationStatus::Tentative,
        "update" => {
            if r.invitation.method != "REQUEST" {
                return Err("Only an invitation can update your calendar.".into());
            }
            if !whole_series {
                return Err(
                    "This update is for one occurrence and cannot be applied on its own yet. Answer it instead."
                        .into(),
                );
            }
            let o = stored
                .ok_or("This meeting is not in your calendar, so there is nothing to update.")?;
            let body = o.effective();
            if invite::compare(&body, &r.invitation).freshness == invite::Freshness::Newer {
                let current =
                    invite::status_of(&body, &r.me).unwrap_or(ParticipationStatus::NeedsAction);
                apply_update(app, &r, &o, &current)?;
            }
            return Ok(nothing_sent);
        }
        "remove" => {
            if r.invitation.method != "CANCEL" {
                return Err("Only a cancelled meeting can be removed.".into());
            }
            if let Some(o) = stored {
                let body = o.effective();
                let result = match invite::recurrence_id(&r.invitation) {
                    Some(rid) if event::is_recurring(&body) => ops::edit_object(
                        &app.store,
                        &clock,
                        o.id,
                        edit::exclude_occurrence(&body, rid),
                    ),
                    _ => ops::delete_object(&app.store, &clock, o.id),
                };
                done(app, result)?;
            }
            return Ok(nothing_sent);
        }
        "declined" => {
            if r.invitation.method != "REQUEST" {
                return Err("Only an invitation can be declined.".into());
            }
            if let Some(o) = stored {
                done(app, ops::delete_object(&app.store, &clock, o.id))?;
            }
            let reply_queued =
                queue_reply(app, &r, &itip::Answer::Reply(ParticipationStatus::Declined))?;
            return Ok(RespondDto { reply_queued });
        }
        _ => return Err("Unknown response.".into()),
    };
    if r.invitation.method != "REQUEST" {
        return Err("Only an invitation can be accepted.".into());
    }
    if let Some(o) = stored.as_ref().filter(|_| whole_series) {
        let body = o.effective();
        if invite::status_of(&body, &r.me).as_ref() == Some(&status) {
            if invite::compare(&body, &r.invitation).freshness == invite::Freshness::Newer {
                apply_update(app, &r, o, &status)?;
            }
            return Ok(nothing_sent);
        }
    }
    let key = edit::my_participant(&r.invitation.body, &r.me)
        .ok_or("You are not on the list of people invited, so NoMailer cannot answer for you.")?;
    let result = match stored {
        // The whole series, or the one occurrence the calendar holds as a
        // single event: either way the stored copy keeps what the server
        // added (card ux-85).
        Some(o) => {
            let body = invite::applied(&o.effective(), &r.invitation, &key, &status)
                .ok_or("You are not on the list of people invited.")?;
            ops::edit_object(&app.store, &clock, o.id, body)
        }
        None => {
            let body: Map<String, Value> =
                edit::with_participation(&r.invitation.body, &key, &status)
                    .ok_or("You are not on the list of people invited.")?;
            let calendars = app
                .store
                .collections(r.account, PimKind::Calendar)
                .map_err(|e| store_error(&e))?;
            let target = calendars
                .iter()
                .find(|c| c.is_default && c.may_write)
                .or_else(|| calendars.iter().find(|c| c.may_write))
                .ok_or("This account has no calendar the invitation can be added to.")?;
            ops::add_received_object(
                &app.store,
                &clock,
                r.account,
                PimKind::Calendar,
                &[target.id],
                body,
            )
            .map(|_| ())
        }
    };
    done(app, result)?;
    let reply_queued = queue_reply(app, &r, &itip::Answer::Reply(status))?;
    Ok(RespondDto { reply_queued })
}

/// Proposes a new time for the meeting in a message (`COUNTER`), as
/// instants in milliseconds since the Unix epoch. Sent to the organizer
/// through the mail queue; nothing in the calendar changes.
pub fn propose_time(app: &App, email_id: i64, start: i64, end: i64) -> Result<(), String> {
    let r = received(app, email_id)?
        .ok_or("This message has no invitation, or it is not downloaded yet.")?;
    if r.invitation.method != "REQUEST" {
        return Err("A new time can only be proposed for an invitation.".into());
    }
    if end <= start {
        return Err("The proposed end must be after the start.".into());
    }
    let answer = itip::Answer::Counter {
        start: start.div_euclid(1000),
        end: end.div_euclid(1000),
    };
    if queue_reply(app, &r, &answer)? {
        Ok(())
    } else {
        Err("This invitation has no organizer to send a proposal to.".into())
    }
}

// ---- free/busy ------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusyDto {
    /// Milliseconds since the Unix epoch.
    start: i64,
    end: i64,
    /// `confirmed`, `tentative` or `unavailable` (out of office).
    status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilityDto {
    email: String,
    /// False when the server cannot tell (unknown person, closed
    /// directory, offline).
    available: bool,
    busy: Vec<BusyDto>,
}

fn busy_dto(list: Vec<BusyPeriod>) -> Vec<BusyDto> {
    list.into_iter()
        .map(|p| BusyDto {
            start: p.start.saturating_mul(1000),
            end: p.end.saturating_mul(1000),
            status: p.status.as_str(),
        })
        .collect()
}

/// The longest range one lookup covers, in seconds.
const MAX_LOOKUP: i64 = 7 * 86_400;

/// Free/busy of `addresses` in `[from, until)` (seconds since the Unix
/// epoch). The user's own addresses come from the local store (their
/// calendars, unsent changes included); the others from the server, which
/// is the one read on a user action besides server search. Nothing is
/// stored. `exclude_event_id` is the event being edited, left out of the
/// user's own row.
pub async fn lookup_availability(
    app: &std::rc::Rc<App>,
    account_id: i64,
    addresses: Vec<String>,
    from: i64,
    until: i64,
    zone: String,
    exclude_event_id: Option<i64>,
) -> Result<Vec<AvailabilityDto>, String> {
    let from = from.clamp(EARLIEST, LATEST);
    let until = until.clamp(from, from.saturating_add(MAX_LOOKUP));
    let account = AccountId(account_id);
    let own = my_addresses(app, account);
    let mine = |a: &str| own.iter().any(|o| o.eq_ignore_ascii_case(a));
    let others: Vec<String> = addresses.iter().filter(|a| !mine(a)).cloned().collect();
    let remote = if others.is_empty() {
        Vec::new()
    } else {
        crate::app::availability(app, account, &others, &own, from, until).await
    };
    let skip = exclude_event_id.map(ObjectId);
    let own_busy = schedule::own_busy(&app.store, account, &own, from, until, &zone, skip)
        .map_err(|e| store_error(&e))?;
    let mut remote = others.iter().zip(remote);
    Ok(addresses
        .iter()
        .map(|a| {
            let found = if mine(a) {
                Availability::Busy(own_busy.clone())
            } else {
                remote
                    .find(|(o, _)| o.eq_ignore_ascii_case(a))
                    .map_or(Availability::NotAvailable, |(_, v)| v)
            };
            match found {
                Availability::Busy(list) => AvailabilityDto {
                    email: a.clone(),
                    available: true,
                    busy: busy_dto(list),
                },
                Availability::NotAvailable => AvailabilityDto {
                    email: a.clone(),
                    available: false,
                    busy: Vec::new(),
                },
            }
        })
        .collect())
}

/// The bytes of an event attachment (card p4-22): from the store, or
/// downloaded on this action and kept.
pub async fn attachment_data(app: &App, event_id: i64, key: &str) -> Result<Vec<u8>, String> {
    use nomailer_core::shell::Clock;
    let object = live(app, event_id)?;
    let found = attach::list(&object.effective())
        .into_iter()
        .find(|a| a.key == key)
        .ok_or("The attachment is no longer on this event.")?;
    if let Some(data) =
        attach::stored_data(&app.store, object.account, &found).map_err(|e| store_error(&e))?
    {
        return Ok(data);
    }
    let mut backend = crate::app::connect(app, object.account).await?;
    attach::download(
        &mut backend,
        &app.store,
        object.account,
        &found,
        BrowserClock.now_unix_millis(),
    )
    .await
    .map_err(|e| ops::describe(&e))
}

// ---- refused changes (card ux-87) ----------------------------------------------

/// A calendar or contacts change the server refused, as the desktop shell
/// lists it (`list_refused_pim_changes`).
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RefusedPimDto {
    id: i64,
    account_id: i64,
    at: i64,
    item: &'static str,
    action: &'static str,
    object_id: Option<i64>,
    collection_id: Option<i64>,
    uid: Option<String>,
    title: String,
    start: Option<String>,
    organizer: Option<String>,
    reason: &'static str,
    open: bool,
}

/// Whether the stored event is someone else's meeting the user is invited
/// to, so its deletion was a Decline.
fn declines(app: &App, account: AccountId, object: Option<ObjectId>) -> bool {
    let Some(o) = object.and_then(|id| app.store.object(id).ok().flatten()) else {
        return false;
    };
    let body = o.effective();
    let me = my_addresses(app, account);
    let organizer = event::view(&body).organizer;
    organizer.is_some_and(|org| !me.iter().any(|m| m.eq_ignore_ascii_case(&org)))
        && edit::my_participant(&body, &me).is_some()
}

/// The account's refused calendar and contacts changes, newest first.
///
/// # Errors
///
/// Fails if the store fails.
pub fn refused_changes(app: &App, account: AccountId) -> Result<Vec<RefusedPimDto>, String> {
    use nomailer_core::pim::refused::{self, RefusedAction, RefusedItem};
    Ok(refused::list(&app.store, account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|v| {
            let c = v.change;
            let decline = c.action == RefusedAction::Delete
                && c.item == RefusedItem::Event
                && declines(app, account, c.object);
            RefusedPimDto {
                id: c.id.0,
                account_id: account.0,
                at: c.at,
                item: c.item.as_str(),
                action: if decline {
                    RefusedAction::Decline.as_str()
                } else {
                    c.action.as_str()
                },
                object_id: c.object.map(|o| o.0),
                collection_id: c.collection.map(|c| c.0),
                uid: c.uid,
                title: c.title,
                start: c.start,
                organizer: c.organizer,
                reason: c.reason.as_str(),
                open: v.open,
            }
        })
        .collect())
}

/// Dismisses one refused change, wherever it is shown.
///
/// # Errors
///
/// Fails when the account has no such record, or the store fails.
pub fn dismiss_refused_change(app: &App, account: AccountId, id: i64) -> Result<(), String> {
    nomailer_core::pim::refused::dismiss(
        &app.store,
        account,
        nomailer_core::pim::refused::RefusedId(id),
    )
    .map_err(|e| pim_error(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::testutil::{NOW, account, block_on, calendar_id, message};
    use nomailer_core::model::OperationKind;
    use serde_json::json;

    fn input(attendees: serde_json::Value) -> EventInput {
        serde_json::from_value(json!({
            "title": "Planning",
            "description": null,
            "location": null,
            "start": "2027-01-15T14:00:00",
            "end": "2027-01-15T15:00:00",
            "timeZone": "UTC",
            "allDay": false,
            "repeatChanged": true,
            "repeat": null,
            "reminderChanged": false,
            "reminderMinutes": null,
            "attendees": attendees,
        }))
        .unwrap()
    }

    fn saves(app: &App, account: AccountId) -> Vec<bool> {
        app.store
            .operations(account)
            .unwrap()
            .into_iter()
            .filter_map(|o| match o.kind {
                OperationKind::SaveObject { notify, .. } => Some(notify),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn calendars_report_whether_the_server_schedules() {
        let (app, id) = account();
        assert!(!list_calendars(&app, id.0).unwrap()[0].can_schedule);
        app.scheduling.borrow_mut().insert(id.0);
        assert!(list_calendars(&app, id.0).unwrap()[0].can_schedule);
    }

    #[test]
    fn a_meeting_notifies_only_when_the_server_schedules() {
        let (app, id) = account();
        let cal = calendar_id(&app, id);
        let guests = json!([{ "email": "guest@example.test", "name": "Guest" }]);
        // The server does not schedule: sending is refused, saving is not.
        let refused = create_event(&app, id.0, cal, input(guests.clone()), Some(true));
        assert!(refused.unwrap_err().contains("does not send"));
        assert!(saves(&app, id).is_empty());
        let saved = create_event(&app, id.0, cal, input(guests.clone()), None).unwrap();
        assert_eq!(saves(&app, id), [false]);

        app.scheduling.borrow_mut().insert(id.0);
        let sent = create_event(&app, id.0, cal, input(guests), Some(true)).unwrap();
        assert_eq!(saves(&app, id), [false, true]);

        let event = load_event(&app, sent, None).unwrap();
        assert!(event.is_organizer && event.can_notify);
        assert_eq!(event.attendees.len(), 1);
        assert_eq!(event.attendees[0].email, "guest@example.test");
        // Saved without sending: the same organizer, no invitation sent yet.
        assert!(load_event(&app, saved, None).unwrap().is_organizer);
    }

    #[test]
    fn an_update_and_a_cancellation_carry_the_flag() {
        let (app, id) = account();
        app.scheduling.borrow_mut().insert(id.0);
        let cal = calendar_id(&app, id);
        let guests = json!([{ "email": "guest@example.test", "name": null }]);
        let event = create_event(&app, id.0, cal, input(guests), None).unwrap();
        move_event(&app, event, None, 3600, Some(true)).unwrap();
        assert_eq!(saves(&app, id), [true]);
        delete_event(&app, event, None, Scope::Series, Some(true)).unwrap();
        let destroys: Vec<bool> = app
            .store
            .operations(id)
            .unwrap()
            .into_iter()
            .filter_map(|o| match o.kind {
                OperationKind::DestroyObject { notify, .. } => Some(notify),
                _ => None,
            })
            .collect();
        // The event had never reached the server, so nothing was left to
        // cancel there; if a destroy was queued it carries the flag.
        assert!(destroys.iter().all(|n| *n));
    }

    const ICS: &str = concat!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nMETHOD:REQUEST\r\n",
        "BEGIN:VEVENT\r\nUID:review@example.test\r\nDTSTAMP:20270101T000000Z\r\n",
        "DTSTART:20270120T140000Z\r\nDTEND:20270120T150000Z\r\nSUMMARY:Design review\r\n",
        "ORGANIZER;CN=Organizer:mailto:organizer@example.test\r\n",
        "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.test\r\n",
        "END:VEVENT\r\nEND:VCALENDAR\r\n",
    );

    fn invitation(app: &App, account: AccountId) -> i64 {
        let raw = format!(
            "From: organizer@example.test\r\nTo: me@example.test\r\nSubject: Invitation\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nYou are invited.\r\n\
             --b\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n{ICS}\r\n--b--\r\n"
        );
        message(app, account, raw.as_bytes()).0
    }

    fn sends(app: &App, account: AccountId) -> usize {
        app.store
            .operations(account)
            .unwrap()
            .into_iter()
            .filter(|o| matches!(o.kind, OperationKind::Send(_)))
            .count()
    }

    #[test]
    fn answering_an_invitation_saves_it_and_queues_the_reply() {
        let (app, id) = account();
        let email = invitation(&app, id);
        let card = load_invitation(&app, email, "UTC".into()).unwrap().unwrap();
        assert!(card.can_respond);
        let sent = respond_invitation(&app, email, "tentative".into()).unwrap();
        assert!(sent.reply_queued);
        assert_eq!(sends(&app, id), 1);
        // The event is in the calendar with the user's answer.
        let stored = load_invitation(&app, email, "UTC".into()).unwrap().unwrap();
        assert_eq!(stored.my_status.as_deref(), Some("tentative"));
        assert!(stored.event_id.is_some());
        // Answering again sends another reply.
        assert!(
            respond_invitation(&app, email, "accepted".into())
                .unwrap()
                .reply_queued
        );
        assert_eq!(sends(&app, id), 2);
    }

    #[test]
    fn declining_sends_a_reply_and_stores_nothing() {
        let (app, id) = account();
        let email = invitation(&app, id);
        let sent = respond_invitation(&app, email, "declined".into()).unwrap();
        assert!(sent.reply_queued);
        assert_eq!(sends(&app, id), 1);
        let card = load_invitation(&app, email, "UTC".into()).unwrap().unwrap();
        assert!(card.event_id.is_none());
    }

    #[test]
    fn a_proposal_is_sent_to_the_organizer_and_checked() {
        let (app, id) = account();
        let email = invitation(&app, id);
        let start = NOW + 86_400_000;
        assert!(propose_time(&app, email, start, start).is_err());
        propose_time(&app, email, start, start + 3_600_000).unwrap();
        assert_eq!(sends(&app, id), 1);
        // A proposal changes nothing in the calendar.
        assert!(
            load_invitation(&app, email, "UTC".into())
                .unwrap()
                .unwrap()
                .event_id
                .is_none()
        );
    }

    #[test]
    fn free_busy_answers_for_the_user_and_marks_others_unavailable_offline() {
        let (app, id) = account();
        let cal = calendar_id(&app, id);
        let event = create_event(&app, id.0, cal, input(json!(null)), None).unwrap();
        let day = 1_800_000_000 - 1_800_000_000 % 86_400; // 2027-01-15T00:00Z
        let answer = block_on(lookup_availability(
            &app,
            id.0,
            vec!["ME@example.test".into(), "guest@example.test".into()],
            day,
            day + 86_400,
            "UTC".into(),
            None,
        ))
        .unwrap();
        assert!(answer[0].available);
        assert_eq!(answer[0].busy.len(), 1);
        assert_eq!(answer[0].busy[0].status, "confirmed");
        // No connection can be made in a test, so the lookup degrades.
        assert!(!answer[1].available && answer[1].busy.is_empty());
        // The event being edited is left out of the user's own row.
        let own = block_on(lookup_availability(
            &app,
            id.0,
            vec!["me@example.test".into()],
            day,
            day + 86_400,
            "UTC".into(),
            Some(event),
        ))
        .unwrap();
        assert!(own[0].available && own[0].busy.is_empty());
    }
}
