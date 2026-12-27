//! Calendar commands for the UI (P3). Each is listed in `build.rs` and
//! granted in `capabilities/main.json`. Queries read only the local store
//! (invariant 1). Changes are written to the store and queued by the core
//! (invariant 2), then the runner is woken. The one read from the server is
//! the free/busy lookup, on a user action, like server search. See the
//! architecture document, "P3: calendar UI" and "P3: sending invitations and
//! free/busy".

use nomailer_core::backend::pim::PimKind;
use nomailer_core::backend::pim::{Availability, BusyPeriod};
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
use tauri::State;

use crate::commands::block_on;
use crate::mail::{App, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = State<'a, std::sync::Arc<App>>;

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
    /// The account's server sends meeting invitations for calendar writes,
    /// or its paired mail account sends them as mail (card p5-15).
    can_schedule: bool,
    /// Invitations from this calendar are sent as mail from this address
    /// (card p5-15, `cal-event-edit-dav`).
    sends_from: Option<SendsFromDto>,
    /// Invitations from this calendar can't be sent: no mail account has
    /// this organizer address (card p5-15).
    no_mail_for: Option<String>,
    /// The user may share the calendar (cards p4-16, p4-17).
    can_share: bool,
    /// The user created it and the server has not confirmed it yet
    /// (card ux-80): "Creating…".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    creating: bool,
    /// Its create waits for the server (offline): "Waiting to create …".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    waiting: bool,
}

impl From<Collection> for CalendarDto {
    fn from(c: Collection) -> Self {
        Self {
            creating: c.is_new(),
            color: c.effective_color().map(str::to_owned),
            color_pending: c.pending_color.is_some(),
            id: c.id.0,
            name: c.name,
            is_default: c.is_default,
            is_visible: c.is_visible,
            may_write: c.may_write,
            may_delete: c.may_delete,
            can_schedule: false,
            sends_from: None,
            no_mail_for: None,
            can_share: c.may_share,
            waiting: false,
        }
    }
}

/// The account's calendars, by sort order and name.
#[tauri::command]
pub fn list_calendars(app: AppState<'_>, account_id: i64) -> Result<Vec<CalendarDto>, String> {
    let account = AccountId(account_id);
    let list = app
        .store
        .collections(account, PimKind::Calendar)
        .map_err(|e| store_error(&e))?;
    let organizer = organizer_me(&app, account)
        .map(|o| o.email)
        .unwrap_or_default();
    let (sends_from, no_mail_for) = invitation_route(&app, account, &organizer);
    let can_schedule = crate::mail::can_schedule(&app, account) || sends_from.is_some();
    let waiting = crate::collections::waiting(&app, account);
    Ok(list
        .into_iter()
        .map(|c| CalendarDto {
            waiting: waiting.contains(&c.id),
            can_schedule,
            sends_from: sends_from.clone(),
            no_mail_for: no_mail_for.clone(),
            ..c.into()
        })
        .collect())
}

/// Sets a calendar's colour, `#rrggbb`. It shows at once and is sent to the
/// server through the operation queue.
#[tauri::command]
pub fn set_calendar_color(
    app: AppState<'_>,
    calendar_id: i64,
    color: String,
) -> Result<(), String> {
    ops::set_collection_color(&app.store, &SystemClock, CollectionId(calendar_id), &color)
        .map_err(|e| match e {
            PimError::Invalid(why) => format!("The colour cannot be used: {why}."),
            PimError::ReadOnly => "This calendar cannot be changed.".into(),
            other => pim_error(&other),
        })?;
    app.wake_queue();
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
pub(crate) fn masks_private(app: &App, account: AccountId) -> bool {
    matches!(app.store.account(account), Ok(Some(a)) if a.parent.is_some())
}

/// The user's addresses in an account's events: its sending identities and
/// its user name; for an account without mail (card p5-15), also the address
/// it was found from and the identities of the mail account that sends its
/// invitations: the paired one, else the user's own mail accounts that have
/// an identity for that address (card ux-81).
pub(crate) fn my_addresses(app: &App, account: AccountId) -> Vec<String> {
    let mut list: Vec<String> = app
        .store
        .identities(account)
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.email)
        .collect();
    if let Ok(Some(a)) = app.store.account(account) {
        if let Some(d) = nomailer_backend_dav::DavAddress::parse(&a.session_url) {
            list.push(d.address);
        }
        if let Some(mail) = a.paired_with {
            list.extend(
                app.store
                    .identities(mail)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|i| i.email),
            );
        } else if nomailer_backend_dav::is_dav(&a.session_url) {
            let own = own_address(&a);
            for mail in mail_accounts_with_identity(app, &own) {
                list.extend(
                    app.store
                        .identities(mail)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|i| i.email),
                );
            }
        }
        list.push(a.username);
    }
    list
}

/// The address a calendar and contacts account was found from, else its user
/// name.
fn own_address(a: &nomailer_core::model::Account) -> String {
    nomailer_backend_dav::DavAddress::parse(&a.session_url)
        .map(|d| d.address)
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| a.username.clone())
}

/// The user's own accounts that send mail and have an identity for `address`,
/// best first: the default account, then the order of the account list
/// (card ux-81). Linked accounts and accounts without mail never qualify.
fn mail_accounts_with_identity(app: &App, address: &str) -> Vec<AccountId> {
    let order = app.store.account_order().unwrap_or_default();
    let default = app.settings.get().default_account;
    let mut found: Vec<AccountId> = app
        .store
        .accounts()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !a.is_linked() && crate::subscription::provides_mail(&a.session_url))
        .filter(|a| has_identity(&app.store.identities(a.id).unwrap_or_default(), address))
        .map(|a| a.id)
        .collect();
    found.sort_by_key(|id| {
        (
            Some(id.0) != default,
            order.iter().position(|o| o == id).unwrap_or(usize::MAX),
        )
    });
    found
}

/// The mail account that sends for `address` on behalf of `account`: its
/// paired mail account when that has an identity for `address`, else the best
/// of the user's own mail accounts that have one (card ux-81).
fn mail_account_for(app: &App, account: AccountId, address: &str) -> Option<AccountId> {
    if let Some(mail) = app
        .store
        .account(account)
        .ok()
        .flatten()
        .and_then(|a| a.paired_with)
        .filter(|m| has_identity(&app.store.identities(*m).unwrap_or_default(), address))
    {
        return Some(mail);
    }
    mail_accounts_with_identity(app, address).into_iter().next()
}

/// The mail account that sends a calendar account's invitations as iMIP
/// (card p5-15, D83, "Scheduling").
#[derive(Debug, Clone)]
struct MailSender {
    mail: AccountId,
    /// The sending address: the organizer's.
    email: String,
    /// The mail account's name.
    account_name: String,
}

/// The mail account that sends the invitations of an account whose
/// invitations go out as mail, when it has an identity for `organizer`: the
/// paired one, else one of the user's own mail accounts (card ux-81).
fn mail_sender(app: &App, account: AccountId, organizer: &str) -> Option<MailSender> {
    if !crate::mail::schedules_by_mail(app, account) {
        return None;
    }
    let mail = mail_account_for(app, account, organizer)?;
    let name = app.store.account(mail).ok()??.name;
    let identity = app
        .store
        .identities(mail)
        .ok()?
        .into_iter()
        .find(|i| i.email.eq_ignore_ascii_case(organizer))?;
    Some(MailSender {
        mail,
        email: identity.email,
        account_name: name,
    })
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendsFromDto {
    /// The address invitations are sent from.
    email: String,
    /// The mail account that sends them.
    account: String,
}

/// How an organizer's invitations would be sent from `account`, for the
/// editor's note (`cal-event-edit-dav`): from a paired mail account, or not
/// at all because none has the organizer's address (`no_mail_for`). Both
/// `None` when the server sends them or the account sends none.
fn invitation_route(
    app: &App,
    account: AccountId,
    organizer: &str,
) -> (Option<SendsFromDto>, Option<String>) {
    if !crate::mail::schedules_by_mail(app, account) {
        return (None, None);
    }
    match mail_sender(app, account, organizer) {
        Some(s) => (
            Some(SendsFromDto {
                email: s.email,
                account: s.account_name,
            }),
            None,
        ),
        None => (None, Some(organizer.to_owned())),
    }
}

pub(crate) fn my_status(view: &event::EventView, me: &[String]) -> Option<String> {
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
#[tauri::command]
pub fn list_occurrences(
    app: AppState<'_>,
    account_id: i64,
    from: i64,
    until: i64,
    zone: String,
) -> Result<Vec<OccurrenceDto>, String> {
    let account = AccountId(account_id);
    let (from, until) = (from.clamp(EARLIEST, LATEST), until.clamp(EARLIEST, LATEST));
    let viewer = ViewerZone::named(&zone, event::year_of(until).saturating_add(1));
    let me = my_addresses(&app, account);
    let mask = masks_private(&app, account);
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
    /// Category names (card p4-23).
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
    /// organizes it and the server, or the paired mail account, sends
    /// them.
    can_notify: bool,
    /// Invitations are sent as mail from this address (card p5-15).
    sends_from: Option<SendsFromDto>,
    /// Invitations can't be sent: no mail account has this organizer
    /// address (card p5-15).
    no_mail_for: Option<String>,
    /// The user is invited by someone else and may answer from the
    /// calendar (`cal-invite-dav-noreply`).
    can_respond: bool,
    /// An answer can't be sent: no mail account for this address of the
    /// user's; it is saved in the calendar only.
    no_reply_for: Option<String>,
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
/// server's upload limit when it is lower (card p4-22).
fn attachment_limit(app: &App, account: AccountId) -> u64 {
    crate::mail::max_upload(app, account).map_or(attach::MAX_ATTACHMENT_BYTES, |m| {
        m.min(attach::MAX_ATTACHMENT_BYTES)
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
#[tauri::command]
pub fn load_event(
    app: AppState<'_>,
    event_id: i64,
    recurrence_id: Option<String>,
) -> Result<EventDto, String> {
    let object = live(&app, event_id)?;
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
    let me = my_addresses(&app, object.account);
    let (may_write, may_delete) = permissions(&app, &object);
    let is_organizer = schedule::is_organizer(&series, &me);
    let (sends_from, no_mail_for) = if is_organizer {
        let organizer = match &view.organizer {
            Some(o) => o.clone(),
            None => organizer_me(&app, object.account)
                .map(|o| o.email)
                .unwrap_or_default(),
        };
        invitation_route(&app, object.account, &organizer)
    } else {
        (None, None)
    };
    let (can_respond, no_reply_for) = match answering(&app, &object, &series, &me) {
        Some((_, from)) if may_write => (true, from.err()),
        _ => (false, None),
    };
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
    let masked = private && masks_private(&app, object.account);
    let dto = EventDto {
        attachments: attach::list(&series).into_iter().map(Into::into).collect(),
        can_attach: may_write,
        max_attachment: attachment_limit(&app, object.account),
        show_as: show_as.as_str(),
        private,
        masked,
        attendees,
        is_organizer,
        can_notify: is_organizer
            && may_write
            && (crate::mail::can_schedule(&app, object.account) || sends_from.is_some()),
        sends_from,
        no_mail_for,
        can_respond,
        no_reply_for,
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
        can_respond: false,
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
    /// The file's bytes in base64, which crosses the bridge more compactly
    /// than a list of numbers.
    data_base64: String,
}

/// Keeps the editor's new files in the store, for the queue to upload.
/// Returns the attachments to write, or `None` when the editor did not
/// change them.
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
        SystemClock.now_unix_millis(),
    )
    .map(Some)
}

/// Removes stored files of an edit that was refused.
fn drop_files(app: &App, files: Option<&attach::StoredFiles>) {
    if let Some(f) = files {
        attach::drop_files(&app.store, f);
    }
}

fn with_files(body: Map<String, Value>, files: Option<&attach::StoredFiles>) -> Map<String, Value> {
    attach::with_files(body, files)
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

fn done(app: &App, result: Result<(), PimError>) -> Result<(), String> {
    result.map_err(|e| pim_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// The user as the organizer of a new meeting: the default sending
/// identity, else, for an account without mail (card p5-15), the address it
/// was found from with the name of the paired mail account's identity for
/// it, else the account name.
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
    let email = nomailer_backend_dav::DavAddress::parse(&a.session_url)
        .map(|d| d.address)
        .filter(|e| !e.trim().is_empty())
        .unwrap_or(a.username);
    let name = mail_account_for(app, account, &email).and_then(|mail| {
        app.store
            .identities(mail)
            .ok()?
            .into_iter()
            .find(|i| i.email.eq_ignore_ascii_case(&email))?
            .name
    });
    Ok(AttendeeInput {
        email,
        name,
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

/// How a write tells the attendees.
#[derive(Debug, Clone)]
enum Notify {
    /// It does not.
    No,
    /// The server sends the scheduling messages.
    Server,
    /// The core sends them as iMIP through the paired mail account's queue
    /// (card p5-15, D83, "Scheduling").
    Mail(MailSender),
}

impl Notify {
    /// The `notify` of the queued write: only the server is asked.
    fn server(&self) -> bool {
        matches!(self, Self::Server)
    }

    /// The body to write: an update sent as mail carries the next
    /// sequence (RFC 5546), which the copy on the server keeps too.
    fn prepared(
        &self,
        before: Option<&Map<String, Value>>,
        body: Map<String, Value>,
    ) -> Map<String, Value> {
        match self {
            Self::Mail(_) => itip::next_sequence(before, &body),
            _ => body,
        }
    }

    /// Refuses before anything is written when the messages cannot be
    /// built.
    fn check(
        &self,
        before: Option<&Map<String, Value>>,
        after: Option<&Map<String, Value>>,
    ) -> Result<(), String> {
        if matches!(self, Self::Mail(_)) {
            let (before, after) = (before.map(with_uid), after.map(with_uid));
            itip::organizer_messages(before.as_ref(), after.as_ref(), 0)
                .map_err(|e| invitation_error(&e))?;
        }
        Ok(())
    }

    /// Holds the messages of a change to `object` the store accepted until
    /// the calendar server has it (card ux-83): a refused change sends
    /// nothing. Call before the queue is woken.
    fn send(
        &self,
        app: &App,
        object: ObjectId,
        before: Option<&Map<String, Value>>,
        after: Option<&Map<String, Value>>,
    ) -> Result<(), String> {
        let Self::Mail(sender) = self else {
            return Ok(());
        };
        crate::held_invitations::hold(app, sender.mail, object, before, after)
    }
}

/// How a write to `body` should notify its attendees: not unless the user
/// asked to and organizes the meeting; then by the server when it sends
/// scheduling messages, else as mail from the paired mail account when it
/// has the organizer's address.
fn check_notify(
    app: &App,
    account: AccountId,
    body: &Map<String, Value>,
    asked: Option<bool>,
) -> Result<Notify, String> {
    if asked != Some(true) {
        return Ok(Notify::No);
    }
    if !schedule::is_organizer(body, &my_addresses(app, account)) {
        return Err(
            "Only the organizer can send updates for this meeting. Save it without sending.".into(),
        );
    }
    // The server sends nothing to an event without attendees; one whose
    // last attendee was just removed still sends that attendee a
    // cancellation.
    if crate::mail::can_schedule(app, account) {
        return Ok(Notify::Server);
    }
    if crate::mail::schedules_by_mail(app, account) {
        let organizer = match event::view(body).organizer {
            Some(o) => o,
            None => organizer_me(app, account)?.email,
        };
        return mail_sender(app, account, &organizer)
            .map(Notify::Mail)
            .ok_or_else(|| {
                format!(
                    "Invitations can't be sent from this calendar: no mail account for {organizer}. Save the event without sending."
                )
            });
    }
    Err("This server does not send meeting invitations. Save the event without sending.".into())
}

/// Creates an event in a calendar and queues it. With `notify`, the server
/// sends the invitations when the queue creates it.
#[tauri::command]
pub fn create_event(
    app: AppState<'_>,
    account_id: i64,
    calendar_id: i64,
    fields: EventInput,
    notify: Option<bool>,
) -> Result<i64, String> {
    let account = AccountId(account_id);
    let (changes, attendees, files) = fields.split();
    let body = edit::new_event(&changes).map_err(|e| edit_error(&e))?;
    let body = with_attendees(&app, account, body, attendees.as_deref())?;
    let notify = check_notify(&app, account, &body, notify)?;
    notify.check(None, Some(&body))?;
    let files = store_files(&app, account, files)?;
    let body = with_files(body, files.as_ref());
    let id = match ops::create_object_notify(
        &app.store,
        &OsRandom,
        &SystemClock,
        account,
        PimKind::Calendar,
        &[CollectionId(calendar_id)],
        body.clone(),
        notify.server(),
    ) {
        Ok(id) => id,
        Err(e) => {
            drop_files(&app, files.as_ref());
            return Err(pim_error(&e));
        }
    };
    // The stored body: the store gave it its `uid`.
    let sent = app
        .store
        .object(id)
        .ok()
        .flatten()
        .map_or(body, |o| o.effective());
    let held = notify.send(&app, id, None, Some(&sent));
    app.wake_queue();
    held?;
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
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn update_event(
    app: AppState<'_>,
    event_id: i64,
    recurrence_id: Option<String>,
    scope: Scope,
    fields: EventInput,
    calendar_id: Option<i64>,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(&app, event_id)?;
    let (changes, attendees, files) = fields.split();
    let files = store_files(&app, object.account, files)?;
    let result = update_inner(
        &app,
        &object,
        recurrence_id,
        scope,
        changes,
        attendees,
        files.as_ref(),
        calendar_id,
        notify,
    );
    if result.is_err() {
        drop_files(&app, files.as_ref());
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_inner(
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
    let clock = SystemClock;
    let target = calendar_id.map(CollectionId);
    match scope {
        Scope::Series | Scope::Occurrence => {
            let body = match scope {
                Scope::Series => edit::apply_to_series(&series, &changes),
                _ => edit::apply_to_occurrence(
                    &series,
                    needs_occurrence(recurrence_id.as_ref())?,
                    &changes,
                ),
            }
            .map_err(|e| edit_error(&e))?;
            // Attachments belong to the series (card p4-22).
            let body = with_files(body, files);
            let body = with_attendees(app, account, body, attendees)?;
            let notify = check_notify(app, account, &body, notify)?;
            let body = notify.prepared(Some(&series), body);
            notify.check(Some(&series), Some(&body))?;
            ops::edit_object_notify(&app.store, &clock, object.id, body.clone(), notify.server())
                .map_err(|e| pim_error(&e))?;
            if scope == Scope::Series
                && let Some(c) = target.filter(|c| object.collections != [*c])
            {
                ops::set_collections(&app.store, &clock, object.id, &[c])
                    .map_err(|e| pim_error(&e))?;
            }
            let held = notify.send(app, object.id, Some(&series), Some(&body));
            app.wake_queue();
            held?;
        }
        Scope::Following => {
            let id = needs_occurrence(recurrence_id.as_ref())?;
            let (first, second) = edit::split(&series, id, &changes).map_err(|e| edit_error(&e))?;
            let second = with_files(second, files);
            let second = with_attendees(app, account, second, attendees)?;
            let notify_second = check_notify(app, account, &second, notify)?;
            let notify_first = check_notify(app, account, &series, notify)?;
            let first = first.map(|b| notify_first.prepared(Some(&series), b));
            notify_second.check(None, Some(&second))?;
            notify_first.check(Some(&series), first.as_ref())?;
            let collections = target.map_or_else(|| object.collections.clone(), |c| vec![c]);
            // The new series first: if it is refused, the old one is untouched.
            let new = ops::create_object_notify(
                &app.store,
                &OsRandom,
                &clock,
                object.account,
                PimKind::Calendar,
                &collections,
                second.clone(),
                notify_second.server(),
            )
            .map_err(|e| pim_error(&e))?;
            match &first {
                Some(body) => ops::edit_object_notify(
                    &app.store,
                    &clock,
                    object.id,
                    body.clone(),
                    notify_first.server(),
                ),
                None => {
                    ops::delete_object_notify(&app.store, &clock, object.id, notify_first.server())
                }
            }
            .map_err(|e| pim_error(&e))?;
            let second = app
                .store
                .object(new)
                .ok()
                .flatten()
                .map_or(second, |o| o.effective());
            let before = match &first {
                Some(_) => series.clone(),
                None => notify_first.prepared(Some(&series), series.clone()),
            };
            let held = notify_second
                .send(app, new, None, Some(&second))
                .and(notify_first.send(app, object.id, Some(&before), first.as_ref()));
            app.wake_queue();
            held?;
        }
    }
    Ok(())
}

/// Moves an event by `delta_seconds` (dragged in a view). An occurrence of
/// a series moves alone, as when it is dragged in Outlook. With `notify`,
/// the server sends the update to the attendees.
#[tauri::command]
pub fn move_event(
    app: AppState<'_>,
    event_id: i64,
    recurrence_id: Option<String>,
    delta_seconds: i64,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(&app, event_id)?;
    let series = object.effective();
    let body = match recurrence_id.filter(|_| event::is_recurring(&series)) {
        Some(id) => {
            let fields = edit::fields(&event::occurrence_body(&series, &id));
            edit::apply_to_occurrence(&series, &id, &edit::moved(&fields, delta_seconds))
                .map_err(|e| edit_error(&e))?
        }
        None => edit::shift(&series, delta_seconds),
    };
    let notify = check_notify(&app, object.account, &series, notify)?;
    let body = notify.prepared(Some(&series), body);
    notify.check(Some(&series), Some(&body))?;
    ops::edit_object_notify(
        &app.store,
        &SystemClock,
        object.id,
        body.clone(),
        notify.server(),
    )
    .map_err(|e| pim_error(&e))?;
    let held = notify.send(&app, object.id, Some(&series), Some(&body));
    app.wake_queue();
    held
}

/// Deletes the series, one occurrence, or the occurrence and the later
/// ones. With `notify` (Cancel meeting), the server sends the cancellation
/// to the attendees.
#[tauri::command]
pub fn delete_event(
    app: AppState<'_>,
    event_id: i64,
    recurrence_id: Option<String>,
    scope: Scope,
    notify: Option<bool>,
) -> Result<(), String> {
    let object = live(&app, event_id)?;
    let series = object.effective();
    let clock = SystemClock;
    let notify = check_notify(&app, object.account, &series, notify)?;
    let scope = if event::is_recurring(&series) {
        scope
    } else {
        Scope::Series
    };
    // What remains of the event: `None` when it is deleted.
    let after = match scope {
        Scope::Series => None,
        Scope::Occurrence => Some(edit::exclude_occurrence(
            &series,
            needs_occurrence(recurrence_id.as_ref())?,
        )),
        Scope::Following => edit::end_before(&series, needs_occurrence(recurrence_id.as_ref())?)
            .map_err(|e| edit_error(&e))?,
    };
    let after = after.map(|b| notify.prepared(Some(&series), b));
    // A cancellation sent as mail carries the next sequence too.
    let before = match &after {
        Some(_) => series.clone(),
        None => notify.prepared(Some(&series), series.clone()),
    };
    notify.check(Some(&before), after.as_ref())?;
    let result = match &after {
        Some(body) => {
            ops::edit_object_notify(&app.store, &clock, object.id, body.clone(), notify.server())
        }
        None => ops::delete_object_notify(&app.store, &clock, object.id, notify.server()),
    };
    result.map_err(|e| pim_error(&e))?;
    let held = notify.send(&app, object.id, Some(&before), after.as_ref());
    app.wake_queue();
    held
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
    /// `newer`, `same` or `older`. `None` when nothing is stored, the
    /// message may not touch the stored event, or it is an invitation to
    /// one occurrence (not applied separately).
    pub(crate) freshness: Option<&'static str>,
    /// The visible fields that differ from the stored event, in the card's
    /// order: `when`, `where`, `title`, `repeats`, `description`. Their old
    /// values are in `previous`, the new ones in this message.
    pub(crate) changes: Vec<&'static str>,
    /// The stored version the message was compared with.
    previous: Option<VersionDto>,
    /// The occurrence a message about one occurrence of a series names.
    recurrence_id: Option<String>,
    /// The message's `SEQUENCE`: above 0, the organizer changed the
    /// meeting since the first invitation.
    sequence: u64,
    /// The meeting's `uid`, to find a refused answer to it (card ux-87).
    uid: Option<String>,
    /// The account whose calendar holds the meeting (the mail account, or a
    /// paired calendar account): where a refused answer is listed.
    account_id: i64,
}

/// A version of a meeting as the invitation card shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    /// Milliseconds since the Unix epoch, of the first occurrence.
    start: Option<i64>,
    end: Option<i64>,
    all_day: bool,
    recurring: bool,
    location: Option<String>,
    title: String,
    /// The first occurrence's recurrence id, to show it in the calendar.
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
    /// The mail account that received it, which sends the reply.
    account: AccountId,
    /// The account whose calendar holds the meeting
    /// ([`calendar_account_for`]).
    calendar: AccountId,
    invitation: invite::Invitation,
    me: Vec<String>,
}

fn has_writable_calendar(app: &App, account: AccountId) -> bool {
    app.store
        .collections(account, PimKind::Calendar)
        .unwrap_or_default()
        .iter()
        .any(|c| c.may_write)
}

/// The account whose calendar holds the meetings a mail account receives:
/// the account itself when it has a calendar to write to, else the
/// calendars and contacts account paired with it (card p5-15), else one
/// paired with nothing whose address is one the mail account sends from
/// (card ux-84, the counterpart of [`mail_account_for`]), else the account
/// itself.
fn calendar_account_for(app: &App, mail: AccountId) -> AccountId {
    if has_writable_calendar(app, mail) {
        return mail;
    }
    let accounts = app.store.accounts().unwrap_or_default();
    if let Some(a) = accounts
        .iter()
        .find(|a| a.paired_with == Some(mail) && has_writable_calendar(app, a.id))
    {
        return a.id;
    }
    // Only one candidate, preferring the mail account's own sign-in
    // address: an identity may be a delegate's address whose calendar the
    // user also added.
    let identities = app.store.identities(mail).unwrap_or_default();
    let username = accounts
        .iter()
        .find(|a| a.id == mail)
        .map(|a| a.username.clone())
        .unwrap_or_default();
    let candidates: Vec<(AccountId, String)> = accounts
        .iter()
        .filter(|a| a.paired_with.is_none() && a.id != mail)
        .filter_map(|a| {
            let d = nomailer_backend_dav::DavAddress::parse(&a.session_url)?;
            (has_identity(&identities, &d.address) && has_writable_calendar(app, a.id))
                .then_some((a.id, d.address))
        })
        .collect();
    let own: Vec<AccountId> = candidates
        .iter()
        .filter(|(_, address)| address.eq_ignore_ascii_case(&username))
        .map(|(id, _)| *id)
        .collect();
    match (own.as_slice(), candidates.as_slice()) {
        ([one], _) | ([], [(one, _)]) => *one,
        _ => mail,
    }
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
        calendar: calendar_account_for(app, locator.account),
        me: my_addresses(app, locator.account),
        invitation,
    }))
}

/// The meeting invitation in a message, or `None` when it has none. Nothing
/// is written (invariant 7).
#[tauri::command]
pub fn load_invitation(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    zone: String,
) -> Result<Option<InvitationDto>, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    invitation_of(&app, email_id, &zone)
}

pub(crate) fn invitation_of(
    app: &App,
    email_id: i64,
    zone: &str,
) -> Result<Option<InvitationDto>, String> {
    let Some(r) = received(app, email_id)? else {
        return Ok(None);
    };
    let view = &r.invitation.view;
    let viewer = ViewerZone::named(zone, 2200);
    let first = event::Series::read(&r.invitation.body, 2200)
        .ok()
        .and_then(|s| s.instances(EARLIEST, LATEST, &viewer).into_iter().next());
    let stored = view
        .uid
        .as_deref()
        .and_then(|uid| stored_by_uid(app, r.calendar, uid));
    let mine = edit::my_participant(&r.invitation.body, &r.me);
    let writable = has_writable_calendar(app, r.calendar);
    let my_status = stored
        .as_ref()
        .and_then(|o| my_status(&event::view(&o.effective()), &r.me))
        .or_else(|| my_status(view, &r.me));
    let recurrence_id = invite::recurrence_id(&r.invitation).map(str::to_owned);
    let comparison = stored.as_ref().and_then(|o| {
        let body = o.effective();
        invite::may_touch(&body, &r.invitation, &r.me).ok()?;
        // An invitation to one occurrence is answered as before; only its
        // cancellation is removed on its own.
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
        account_id: r.calendar.0,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RespondDto {
    /// A reply to the organizer was queued (sent at once when online).
    pub(crate) reply_queued: bool,
}

/// `body` with a `uid`, as the store gives a new event one only when it
/// is written: a check before the write must not fail for its lack.
fn with_uid(body: &Map<String, Value>) -> Map<String, Value> {
    let mut out = body.clone();
    out.entry("uid")
        .or_insert_with(|| Value::String("unsaved@nomailer.invalid".into()));
    out
}

/// An organizer's message that cannot be built or queued.
fn invitation_error(e: &itip::ItipError) -> String {
    match e {
        itip::ItipError::Invalid(why) => format!("The invitations cannot be sent: {why}."),
        itip::ItipError::Queue(e) => crate::mail::queue_error(e),
    }
}

fn itip_error(e: &itip::ItipError) -> String {
    match e {
        itip::ItipError::Invalid(why) => format!("The answer cannot be sent: {why}."),
        itip::ItipError::Queue(e) => crate::mail::queue_error(e),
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

/// The user as the attendee who answers `r`'s organizer; `None` when the
/// invitation names no organizer or the user organizes it, so no reply is
/// sent.
fn replier(r: &Received) -> Result<Option<itip::Attendee>, String> {
    let Some(organizer) = r.invitation.view.organizer.as_deref() else {
        return Ok(None);
    };
    if r.me.iter().any(|m| m.eq_ignore_ascii_case(organizer)) {
        return Ok(None);
    }
    me_in(r)
        .map(Some)
        .ok_or_else(|| "You are not on the list of people invited.".into())
}

/// Refuses an answer before the calendar is written when its reply could
/// not be built or sent from `mail` (card ux-86: the reply is queued only
/// after the write).
fn check_reply(
    app: &App,
    mail: AccountId,
    invitation: &Map<String, Value>,
    me: &itip::Attendee,
    status: &ParticipationStatus,
) -> Result<(), String> {
    itip::build(invitation, me, &itip::Answer::Reply(status.clone()), 0)
        .map_err(|e| itip_error(&e))?;
    if app
        .store
        .identities(mail)
        .map_err(|e| store_error(&e))?
        .is_empty()
    {
        return Err(itip_error(&itip::ItipError::Invalid(
            "the account has no sending address; sync the account first",
        )));
    }
    Ok(())
}

/// Sends the reply for an answer written to `object` once the calendar
/// server has it (card ux-86), or at once when the meeting is already gone
/// from the store (it never reached the server). Call after the answer is
/// queued and before the queue is woken.
fn reply_after_write(
    app: &App,
    mail: AccountId,
    object: ObjectId,
    invitation: &Map<String, Value>,
    me: &itip::Attendee,
    status: &ParticipationStatus,
    removes: bool,
) -> Result<(), String> {
    use crate::held_invitations::ReplyHold;
    match crate::held_invitations::hold_reply(app, mail, object, invitation, me, status, removes)? {
        ReplyHold::Held | ReplyHold::Dropped => return Ok(()),
        ReplyHold::SendNow => {}
    }
    itip::queue(
        &app.store,
        &OsRandom,
        &SystemClock,
        mail,
        invitation,
        me,
        &itip::Answer::Reply(status.clone()),
    )
    .map(|_| ())
    .map_err(|e| itip_error(&e))
}

/// Queues the iMIP reply to the organizer at once, for an answer that
/// writes nothing to the calendar, when the invitation has an organizer who
/// is not the user. Returns whether one was queued.
fn queue_reply(app: &App, r: &Received, answer: &itip::Answer) -> Result<bool, String> {
    let Some(me) = replier(r)? else {
        return Ok(false);
    };
    itip::queue(
        &app.store,
        &OsRandom,
        &SystemClock,
        r.account,
        &r.invitation.body,
        &me,
        answer,
    )
    .map_err(|e| itip_error(&e))?;
    app.wake_queue();
    Ok(true)
}

/// Writes an organizer's update of the whole series into the stored copy
/// `o` (card ux-84): the message's event with `status` as the user's
/// answer and the user's own reminders, colour and keywords kept. One queued
/// edit without `notify`, so the server is not asked to send anything; the
/// caller decides whether a reply goes out.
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
    done(app, ops::edit_object(&app.store, &SystemClock, o.id, body))
}

/// Answers an invitation: `accepted` or `tentative` stores the event (or
/// updates the stored one) with the user's status; `declined` removes a
/// stored copy; `update` applies an organizer's update to the stored copy
/// and keeps the answer; `remove` takes a cancelled meeting, or the one
/// cancelled occurrence of it, out of the calendar. Everything goes through
/// the queue. A reply is sent to the organizer through the mail queue
/// (architecture document, "P3: sending invitations and free/busy") only
/// when the answer changes: `update`, `remove` and choosing the answer the
/// calendar already holds send nothing (card ux-84).
#[tauri::command]
pub fn respond_invitation(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    response: String,
) -> Result<RespondDto, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    respond(&app, email_id, &response)
}

pub(crate) fn respond(app: &App, email_id: i64, response: &str) -> Result<RespondDto, String> {
    let r = received(app, email_id)?
        .ok_or("This message has no invitation, or it is not downloaded yet.")?;
    let uid = r
        .invitation
        .view
        .uid
        .clone()
        .ok_or("The invitation has no identifier and cannot be added.")?;
    let stored = stored_by_uid(app, r.calendar, &uid);
    if let Some(o) = &stored {
        invite::may_change(&o.effective(), &r.invitation, &r.me)
            .map_err(|why| format!("The meeting in your calendar was not changed: {why}."))?;
    }
    let whole_series = invite::recurrence_id(&r.invitation).is_none();
    // A message about one occurrence of a series in the calendar would
    // replace or delete the whole series; only its cancellation is applied
    // on its own (as an exclusion).
    if !whole_series
        && response != "remove"
        && stored
            .as_ref()
            .is_some_and(|o| event::is_recurring(&o.effective()))
    {
        return Err("This message is about one occurrence of a repeating meeting in your calendar, which NoMailer cannot answer on its own yet. Answer the meeting from Calendar.".into());
    }
    let clock = SystemClock;
    let nothing_sent = RespondDto {
        reply_queued: false,
    };
    let status = match response {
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
            let declined = ParticipationStatus::Declined;
            let Some(o) = stored else {
                // Nothing to write: the reply goes at once.
                let reply_queued = queue_reply(app, &r, &itip::Answer::Reply(declined))?;
                return Ok(RespondDto { reply_queued });
            };
            // Removing the stored copy: the reply waits for the server to
            // remove it (card ux-86), whoever sends the account's replies
            // (the server sends none for a deletion).
            let me = replier(&r)?;
            if let Some(me) = &me {
                check_reply(app, r.account, &r.invitation.body, me, &declined)?;
            }
            ops::delete_object(&app.store, &clock, o.id).map_err(|e| pim_error(&e))?;
            let sent = me.as_ref().map_or(Ok(()), |me| {
                reply_after_write(
                    app,
                    r.account,
                    o.id,
                    &r.invitation.body,
                    me,
                    &declined,
                    true,
                )
            });
            // Woken also when the reply failed: the deletion is queued.
            app.wake_queue();
            sent?;
            return Ok(RespondDto {
                reply_queued: me.is_some(),
            });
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
    // The server sends the reply itself for a change to its copy; not for
    // a copy the app adds (unverified) or deletes (checked: nothing sent).
    let by_server = stored.is_some() && crate::mail::replies_by_server(app, r.calendar);
    let me = if by_server { None } else { replier(&r)? };
    if let Some(me) = &me {
        check_reply(app, r.account, &r.invitation.body, me, &status)?;
    }
    let written = match stored {
        // The whole series, or the one occurrence the calendar holds as a
        // single event: either way the stored copy keeps what the server
        // added (card ux-85).
        Some(o) => {
            let body = invite::applied(&o.effective(), &r.invitation, &key, &status)
                .ok_or("You are not on the list of people invited.")?;
            ops::edit_object(&app.store, &clock, o.id, body).map(|()| o.id)
        }
        None => {
            let body: Map<String, Value> =
                edit::with_participation(&r.invitation.body, &key, &status)
                    .ok_or("You are not on the list of people invited.")?;
            let calendars = app
                .store
                .collections(r.calendar, PimKind::Calendar)
                .map_err(|e| store_error(&e))?;
            let target = calendars
                .iter()
                .find(|c| c.is_default && c.may_write)
                .or_else(|| calendars.iter().find(|c| c.may_write))
                .ok_or("This account has no calendar the invitation can be added to.")?;
            ops::add_received_object(
                &app.store,
                &clock,
                r.calendar,
                PimKind::Calendar,
                &[target.id],
                body,
            )
        }
    };
    let id = written.map_err(|e| pim_error(&e))?;
    if by_server {
        app.wake_queue();
        return Ok(RespondDto { reply_queued: true });
    }
    // Sent once the calendar server has the answer; a refused write sends
    // nothing (card ux-86).
    let sent = me.as_ref().map_or(Ok(()), |me| {
        reply_after_write(app, r.account, id, &r.invitation.body, me, &status, false)
    });
    // Woken also when the reply failed: the answer is queued.
    app.wake_queue();
    sent?;
    Ok(RespondDto {
        reply_queued: me.is_some(),
    })
}

/// Proposes a new time for the meeting in a message (`COUNTER`), as
/// instants in milliseconds since the Unix epoch. Sent to the organizer
/// through the mail queue; nothing in the calendar changes.
#[tauri::command]
pub fn propose_time(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    start: i64,
    end: i64,
) -> Result<(), String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let r = received(&app, email_id)?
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
    if queue_reply(&app, &r, &answer)? {
        Ok(())
    } else {
        Err("This invitation has no organizer to send a proposal to.".into())
    }
}

/// The account that sends the user's answer to a meeting in `account`'s
/// calendar: the account itself when it sends mail, else its paired mail
/// account (card p5-15), else any of the user's own mail accounts with an
/// identity for `email`, the default account first (card ux-81).
fn reply_account(app: &App, account: AccountId, email: &str) -> Option<AccountId> {
    if has_identity(&app.store.identities(account).unwrap_or_default(), email) {
        return Some(account);
    }
    mail_account_for(app, account, email)
}

/// Whether one of `identities` sends from `email`: a reply must come
/// from the address that was invited, or the organizer cannot match it.
fn has_identity(identities: &[nomailer_core::model::Identity], email: &str) -> bool {
    sends_from(identities.iter().map(|i| i.email.as_str()), email)
}

fn sends_from<'a>(mut emails: impl Iterator<Item = &'a str>, email: &str) -> bool {
    emails.any(|e| e.eq_ignore_ascii_case(email))
}

/// The user's participant in a meeting someone else organizes, and the
/// account that would send the answer (`Ok(None)` when the event's server
/// sends it itself, `Err` with the user's address when
/// none can). `None` when the user is not invited, organizes it, or it
/// names no organizer.
fn answering(
    app: &App,
    object: &StoredObject,
    series: &Map<String, Value>,
    me: &[String],
) -> Option<(itip::Attendee, Result<Option<AccountId>, String>)> {
    let view = event::view(series);
    let organizer = view.organizer.as_deref()?;
    if me.iter().any(|m| m.eq_ignore_ascii_case(organizer)) {
        return None;
    }
    let key = edit::my_participant(series, me)?;
    let p = view.participants.iter().find(|p| p.key == key)?;
    let attendee = itip::Attendee {
        email: p.email.clone()?,
        name: p.name.clone(),
    };
    let from = if crate::mail::replies_by_server(app, object.account) {
        Ok(None)
    } else {
        reply_account(app, object.account, &attendee.email)
            .map(Some)
            .ok_or(attendee.email.clone())
    };
    Some((attendee, from))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRespondDto {
    /// A reply to the organizer was queued (sent at once when online).
    reply_queued: bool,
    /// No reply was sent: no mail account for this address. The answer is
    /// saved in the calendar only.
    no_reply_for: Option<String>,
}

/// Answers a meeting in the calendar that someone else organizes
/// (`cal-invite-dav-noreply`): `accepted`, `tentative` or `declined` is
/// stored as the user's status through the queue, and a reply goes to the
/// organizer through the mail queue of [`reply_account`]; when no account
/// can send it, the answer stays in the calendar only.
#[tauri::command]
pub fn respond_event(
    app: AppState<'_>,
    event_id: i64,
    response: String,
) -> Result<EventRespondDto, String> {
    answer_event(&app, event_id, &response)
}

pub(crate) fn answer_event(
    app: &App,
    event_id: i64,
    response: &str,
) -> Result<EventRespondDto, String> {
    let object = live(app, event_id)?;
    let series = object.effective();
    let status = match response {
        "accepted" => ParticipationStatus::Accepted,
        "tentative" => ParticipationStatus::Tentative,
        "declined" => ParticipationStatus::Declined,
        _ => return Err("Unknown response.".into()),
    };
    let me = my_addresses(app, object.account);
    let (attendee, from) = answering(app, &object, &series, &me).ok_or(
        "You are not invited to this meeting by someone else, so there is nothing to answer.",
    )?;
    if !permissions(app, &object).0 {
        return Err(pim_error(&PimError::ReadOnly));
    }
    let key =
        edit::my_participant(&series, &me).ok_or("You are not on the list of people invited.")?;
    let body = edit::with_participation(&series, &key, &status)
        .ok_or("You are not on the list of people invited.")?;
    if let Ok(Some(account)) = &from {
        check_reply(app, *account, &series, &attendee, &status)?;
    }
    ops::edit_object(&app.store, &SystemClock, object.id, body).map_err(|e| pim_error(&e))?;
    let out = match from {
        Ok(Some(account)) => {
            // Sent once the calendar server has the answer (card ux-86).
            let sent =
                reply_after_write(app, account, object.id, &series, &attendee, &status, false);
            if let Err(e) = sent {
                // The answer is queued all the same.
                app.wake_queue();
                return Err(e);
            }
            EventRespondDto {
                reply_queued: true,
                no_reply_for: None,
            }
        }
        // The server sends the reply for the stored change.
        Ok(None) => EventRespondDto {
            reply_queued: true,
            no_reply_for: None,
        },
        Err(email) => EventRespondDto {
            reply_queued: false,
            no_reply_for: Some(email),
        },
    };
    app.wake_queue();
    Ok(out)
}

// ---- refused changes (card ux-87) ----------------------------------------------

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RefusedPimDto {
    id: i64,
    account_id: i64,
    /// Milliseconds since the Unix epoch.
    at: i64,
    /// `event`, `contact`, `group`, `calendar` or `addressBook`.
    item: &'static str,
    /// `accept`, `tentative`, `decline`, `create`, `save`, `move`,
    /// `delete`, `colour` or `share`.
    action: &'static str,
    object_id: Option<i64>,
    collection_id: Option<i64>,
    uid: Option<String>,
    title: String,
    start: Option<String>,
    organizer: Option<String>,
    /// `permission`, `changed`, `gone`, `full` or `other`; the UI words it.
    reason: &'static str,
    /// The item is still on the server: offer Open.
    open: bool,
}

/// Whether the stored event is someone else's meeting the user is invited
/// to, so its deletion was a Decline (architecture document, "Refused
/// calendar and contacts changes").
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

pub(crate) fn refused_changes(app: &App, account: AccountId) -> Result<Vec<RefusedPimDto>, String> {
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

/// The account's calendar and contacts changes the server refused, newest
/// first (card ux-87).
///
/// A message window sees only the refused changes of the meeting its
/// message invites to, in the account that holds the meeting (card ux-90).
#[tauri::command]
pub fn list_refused_pim_changes(
    webview: tauri::Webview,
    app: AppState<'_>,
    account_id: i64,
) -> Result<Vec<RefusedPimDto>, String> {
    let all = refused_changes(&app, AccountId(account_id))?;
    match message_window_meeting(&app, webview.label())? {
        None => Ok(all),
        Some((calendar, uid)) => Ok(narrowed_to_meeting(
            all,
            calendar,
            account_id,
            uid.as_deref(),
        )),
    }
}

/// For a message window, the account holding its message's meeting and the
/// meeting's `uid`; `None` for any other window, which is not limited.
fn message_window_meeting(app: &App, label: &str) -> Result<Option<(i64, Option<String>)>, String> {
    let Some(email) = crate::windows::message_window_email(label) else {
        return Ok(None);
    };
    let r = received(app, email?)?
        .ok_or("This message has no invitation, or it is not downloaded yet.")?;
    Ok(Some((r.calendar.0, r.invitation.view.uid.clone())))
}

/// The refused changes a message window may see: none unless `account_id`
/// is the meeting's account, then only those about the meeting itself.
fn narrowed_to_meeting(
    all: Vec<RefusedPimDto>,
    calendar: i64,
    account_id: i64,
    uid: Option<&str>,
) -> Vec<RefusedPimDto> {
    let Some(uid) = uid.filter(|_| account_id == calendar) else {
        return Vec::new();
    };
    all.into_iter()
        .filter(|r| r.uid.as_deref() == Some(uid))
        .collect()
}

/// Dismisses one refused change, wherever it is shown.
#[tauri::command]
pub fn dismiss_refused_pim_change(
    webview: tauri::Webview,
    app: AppState<'_>,
    account_id: i64,
    id: i64,
) -> Result<(), String> {
    if let Some((calendar, uid)) = message_window_meeting(&app, webview.label())? {
        let all = refused_changes(&app, AccountId(account_id))?;
        let mine = narrowed_to_meeting(all, calendar, account_id, uid.as_deref());
        if !mine.iter().any(|r| r.id == id) {
            return Err("This window can only dismiss the answers to its own meeting.".into());
        }
    }
    nomailer_core::pim::refused::dismiss(
        &app.store,
        AccountId(account_id),
        nomailer_core::pim::refused::RefusedId(id),
    )
    .map_err(|e| pim_error(&e))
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
#[tauri::command]
pub async fn lookup_availability(
    app: AppState<'_>,
    account_id: i64,
    addresses: Vec<String>,
    from: i64,
    until: i64,
    zone: String,
    exclude_event_id: Option<i64>,
) -> Result<Vec<AvailabilityDto>, String> {
    let app = std::sync::Arc::clone(&app);
    let from = from.clamp(EARLIEST, LATEST);
    let until = until.clamp(from, from.saturating_add(MAX_LOOKUP));
    crate::commands::blocking(move || {
        let account = AccountId(account_id);
        let own = my_addresses(&app, account);
        let mine = |a: &str| own.iter().any(|o| o.eq_ignore_ascii_case(a));
        let others: Vec<String> = addresses.iter().filter(|a| !mine(a)).cloned().collect();
        let remote = if others.is_empty() {
            Vec::new()
        } else {
            crate::commands::block_on(crate::mail::availability(
                &app, account, &others, &own, from, until,
            ))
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
    })
    .await
}

fn find_attachment(
    app: &App,
    event_id: i64,
    key: &str,
) -> Result<(AccountId, attach::EventAttachment), String> {
    let object = live(app, event_id)?;
    let found = attach::list(&object.effective())
        .into_iter()
        .find(|a| a.key == key)
        .ok_or("The attachment is no longer on this event.")?;
    Ok((object.account, found))
}

/// The name and content of an event attachment, for the window of an Office file (card ux-142).
/// Blocks; downloads it when it is not stored.
pub fn attachment_of(app: &App, event_id: i64, key: &str) -> Result<(String, Vec<u8>), String> {
    let (account, found) = find_attachment(app, event_id, key)?;
    let data = block_on(crate::mail::event_attachment(app, account, &found))?;
    Ok((found.name, data))
}

/// The bytes of an event attachment, for the preview (card p4-22): from the
/// store, or downloaded on this action.
#[tauri::command]
pub async fn event_attachment_data(
    app: AppState<'_>,
    event_id: i64,
    key: String,
) -> Result<tauri::ipc::Response, String> {
    let app = std::sync::Arc::clone(&app);
    crate::commands::blocking(move || {
        let (account, found) = find_attachment(&app, event_id, &key)?;
        let data = block_on(crate::mail::event_attachment(&app, account, &found))?;
        Ok(tauri::ipc::Response::new(data))
    })
    .await
}

/// Saves an event attachment where the user chooses, or opens it with the
/// system's default application, as `save_attachment` does for mail.
#[tauri::command]
pub async fn save_event_attachment(
    app: AppState<'_>,
    event_id: i64,
    key: String,
    open: bool,
) -> Result<Option<String>, String> {
    let app = std::sync::Arc::clone(&app);
    crate::commands::blocking(move || {
        let (account, found) = find_attachment(&app, event_id, &key)?;
        let data = block_on(crate::mail::event_attachment(&app, account, &found))?;
        crate::files::save_or_open_bytes(&found.name, &data, open, &format!("e{event_id}"))
    })
    .await
}

#[cfg(test)]
mod invitation_check_tests {
    use super::*;

    #[test]
    fn a_new_meeting_sent_as_mail_passes_the_check_before_it_has_a_uid() {
        let changes = edit::EventChanges {
            title: "Synthetic meeting".into(),
            description: None,
            location: None,
            start: "2027-03-15T10:00:00".into(),
            end: "2027-03-15T11:00:00".into(),
            time_zone: Some("Europe/Berlin".into()),
            all_day: false,
            repeat: edit::Choice::Keep,
            reminder_minutes: edit::Choice::Keep,
            categories: None,
            show_as: None,
            private: None,
        };
        let input = |email: &str| schedule::AttendeeInput {
            email: email.into(),
            name: None,
            kind: None,
        };
        let body = schedule::with_attendees(
            &edit::new_event(&changes).unwrap(),
            &[input("ann@example.test")],
            &input("me@example.test"),
        );
        assert!(!body.contains_key("uid"));
        let notify = Notify::Mail(MailSender {
            mail: AccountId(1),
            email: "me@example.test".into(),
            account_name: "Mail".into(),
        });
        assert_eq!(notify.check(None, Some(&body)), Ok(()));
        assert_eq!(notify.check(Some(&body), None), Ok(()));
    }

    #[test]
    fn a_reply_needs_an_identity_for_the_invited_address() {
        let list = ["a@example.test"];
        assert!(!sends_from(list.into_iter(), "b@example.test"));
        assert!(sends_from(list.into_iter(), "A@example.test"));
    }
}

#[cfg(test)]
mod unpaired_sender_tests {
    use super::*;
    use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
    use nomailer_core::model::NewAccount;

    const MAIL_URL: &str = "https://mail.example.test/jmap";
    const DAV_URL: &str = "dav://dav.example.test/?cal=https%3A%2F%2Fdav.example.test%2Fu%2F&address=ann%40example.test&via=manual&sched=none";

    fn add(app: &App, name: &str, url: &str, user: &str) -> AccountId {
        app.store
            .create_account(&NewAccount {
                name: name.into(),
                session_url: url.into(),
                username: user.into(),
            })
            .unwrap()
    }

    fn identify(app: &App, account: AccountId, email: &str) {
        app.store
            .replace_identities(
                account,
                &[RemoteIdentity {
                    id: RemoteIdentityId(format!("i-{email}")),
                    name: Some("Ann".into()),
                    email: email.into(),
                    text_signature: String::new(),
                    html_signature: String::new(),
                }],
            )
            .unwrap();
    }

    /// Card ux-87: a refused deletion of someone else's meeting the user is
    /// invited to reads as a refused Decline; of the user's own, a Delete.
    #[test]
    fn a_refused_deletion_of_an_invitation_reads_as_a_decline() {
        use nomailer_core::backend::pim::{RemoteCollection, RemoteCollectionId, RemoteObjectId};
        use nomailer_core::pim::refused::{
            RefusalReason, RefusedAction, RefusedChange, RefusedId, RefusedItem,
        };
        use nomailer_core::pim::store::ServerWrite;
        with_app("ux87-decline", |app, dav| {
            app.store
                .replace_collections(
                    dav,
                    PimKind::Calendar,
                    &[RemoteCollection {
                        id: RemoteCollectionId("work".into()),
                        name: "Work".into(),
                        color: None,
                        sort_order: 0,
                        is_default: true,
                        is_visible: true,
                        may_write: true,
                        may_delete: true,
                        may_share: false,
                        share_with: None,
                    }],
                )
                .unwrap();
            let meeting = |uid: &str, organizer: &str| -> Map<String, Value> {
                serde_json::json!({"@type": "Event", "uid": uid, "title": "Review",
                "start": "2026-11-27T15:00:00",
                "organizer": format!("mailto:{organizer}"),
                "participants": {
                    "o": {"email": organizer, "roles": {"owner": true}},
                    "a": {"email": "ann@example.test", "roles": {"attendee": true}}
                }})
                .as_object()
                .cloned()
                .unwrap()
            };
            let mut ids = Vec::new();
            for (uid, organizer) in [
                ("u-theirs", "lan@example.test"),
                ("u-mine", "ann@example.test"),
            ] {
                let body = meeting(uid, organizer);
                app.store
                    .write_server_objects(
                        dav,
                        PimKind::Calendar,
                        &[ServerWrite {
                            local: None,
                            remote_id: RemoteObjectId(format!("r-{uid}")),
                            uid: uid.into(),
                            index: nomailer_core::pim::index(PimKind::Calendar, &body),
                            body,
                            collections: vec![RemoteCollectionId("work".into())],
                        }],
                    )
                    .unwrap();
                let id = app
                    .store
                    .objects_by_uid(dav, PimKind::Calendar, &[uid.to_owned()])
                    .unwrap()[0]
                    .id;
                app.store
                    .add_refused_change(&RefusedChange {
                        id: RefusedId(0),
                        account: dav,
                        at: 1,
                        item: RefusedItem::Event,
                        action: RefusedAction::Delete,
                        object: Some(id),
                        collection: None,
                        uid: Some(uid.into()),
                        title: "Review".into(),
                        start: None,
                        organizer: Some(organizer.into()),
                        reason: RefusalReason::Permission,
                    })
                    .unwrap();
                ids.push(id);
            }
            let listed = refused_changes(app, dav).unwrap();
            let actions: Vec<_> = listed
                .iter()
                .map(|r| (r.uid.as_deref(), r.action, r.open))
                .collect();
            assert_eq!(
                actions,
                [
                    (Some("u-mine"), "delete", true),
                    (Some("u-theirs"), "decline", true)
                ]
            );
        });
    }

    /// A calendar account on a server without scheduling, and a hook to
    /// run with the app; the temporary directory goes afterwards.
    fn with_app(name: &str, run: impl FnOnce(&App, AccountId)) {
        let (app, dir) = crate::dev_server_account_settings_test::test_app(name);
        let dav = add(&app, "Calendar", DAV_URL, "ann");
        app.settings
            .update(|s| s.imip_accounts.push(dav.0))
            .unwrap();
        run(&app, dav);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn mail_of(notify: Option<MailSender>) -> Option<AccountId> {
        notify.map(|s| s.mail)
    }

    #[test]
    fn an_unpaired_account_sends_through_a_mail_account_with_the_address() {
        with_app("ux81-match", |app, dav| {
            let other = add(app, "Other", MAIL_URL, "bob@example.test");
            identify(app, other, "bob@example.test");
            let mail = add(app, "Mail", MAIL_URL, "ann@example.test");
            identify(app, mail, "ANN@example.test");
            let sender = mail_sender(app, dav, "ann@example.test").unwrap();
            assert_eq!(sender.mail, mail);
            assert_eq!(sender.account_name, "Mail");
            assert_eq!(
                invitation_route(app, dav, "ann@example.test").0,
                Some(SendsFromDto {
                    email: "ANN@example.test".into(),
                    account: "Mail".into()
                })
            );
        });
    }

    #[test]
    fn no_matching_identity_is_still_no_mail_account_for_the_address() {
        with_app("ux81-none", |app, dav| {
            let mail = add(app, "Mail", MAIL_URL, "bob@example.test");
            identify(app, mail, "bob@example.test");
            assert!(mail_sender(app, dav, "ann@example.test").is_none());
            assert_eq!(
                invitation_route(app, dav, "ann@example.test"),
                (None, Some("ann@example.test".into()))
            );
        });
    }

    #[test]
    fn linked_accounts_and_accounts_without_mail_never_send() {
        with_app("ux81-skip", |app, dav| {
            let parent = add(app, "Mail", MAIL_URL, "bob@example.test");
            let sub = add(app, "Calendar feed", "ics://feeds.example.test/a.ics", "x");
            identify(app, sub, "ann@example.test");
            let other = add(app, "Other", DAV_URL, "ann");
            identify(app, other, "ann@example.test");
            let linked = app
                .store
                .replace_linked_accounts(
                    parent,
                    &[nomailer_core::model::LinkedAccount {
                        remote_account: "shared-1".into(),
                        name: "Shared".into(),
                        owner_email: Some("ann@example.test".into()),
                    }],
                )
                .unwrap()[0];
            identify(app, linked, "ann@example.test");
            assert!(mail_sender(app, dav, "ann@example.test").is_none());
        });
    }

    #[test]
    fn the_paired_mail_account_wins_over_another_match() {
        with_app("ux81-paired", |app, dav| {
            let first = add(app, "First", MAIL_URL, "ann@example.test");
            identify(app, first, "ann@example.test");
            let paired = add(app, "Paired", MAIL_URL, "ann@example.test");
            identify(app, paired, "ann@example.test");
            app.store
                .set_account_pairing(dav, Some(paired), true)
                .unwrap();
            assert_eq!(
                mail_of(mail_sender(app, dav, "ann@example.test")),
                Some(paired)
            );
        });
    }

    #[test]
    fn the_default_account_wins_among_several_matches() {
        with_app("ux81-default", |app, dav| {
            let first = add(app, "First", MAIL_URL, "ann@example.test");
            identify(app, first, "ann@example.test");
            let second = add(app, "Second", MAIL_URL, "ann@example.test");
            identify(app, second, "ann@example.test");
            assert_eq!(
                mail_of(mail_sender(app, dav, "ann@example.test")),
                Some(first),
                "the first in the list without a default"
            );
            app.store.set_account_order(&[second, first, dav]).unwrap();
            assert_eq!(
                mail_of(mail_sender(app, dav, "ann@example.test")),
                Some(second),
                "the list's order"
            );
            app.settings
                .update(|s| s.default_account = Some(first.0))
                .unwrap();
            assert_eq!(
                mail_of(mail_sender(app, dav, "ann@example.test")),
                Some(first),
                "the default"
            );
        });
    }

    /// Card ux-83: the invitation of a new meeting waits for the calendar
    /// server, so one the server refuses is never announced.
    #[test]
    fn mail_invitations_wait_for_the_calendar_write() {
        with_app("ux83-notify", |app, dav| {
            let mail = add(app, "Mail", MAIL_URL, "ann@example.test");
            identify(app, mail, "ann@example.test");
            app.store
                .replace_collections(
                    dav,
                    PimKind::Calendar,
                    &[nomailer_core::backend::pim::RemoteCollection {
                        id: nomailer_core::backend::pim::RemoteCollectionId("/u/work/".into()),
                        name: "Work".into(),
                        color: None,
                        sort_order: 0,
                        is_default: true,
                        is_visible: true,
                        may_write: true,
                        may_delete: true,
                        may_share: false,
                        share_with: None,
                    }],
                )
                .unwrap();
            let work = app.store.collections(dav, PimKind::Calendar).unwrap()[0].id;
            let body = schedule::with_attendees(
                &serde_json::json!({
                    "@type": "Event",
                    "title": "Synthetic meeting",
                    "start": "2027-03-01T09:00:00",
                    "timeZone": "Europe/Berlin",
                    "duration": "PT1H",
                })
                .as_object()
                .unwrap()
                .clone(),
                &[AttendeeInput {
                    email: "bob@example.test".into(),
                    name: None,
                    kind: None,
                }],
                &organizer_me(app, dav).unwrap(),
            );
            let notify = check_notify(app, dav, &body, Some(true)).unwrap();
            assert!(matches!(&notify, Notify::Mail(s) if s.mail == mail));
            let id = ops::create_object_notify(
                &app.store,
                &OsRandom,
                &SystemClock,
                dav,
                PimKind::Calendar,
                &[work],
                body,
                notify.server(),
            )
            .unwrap();
            let sent = app.store.object(id).unwrap().unwrap().effective();
            notify.send(app, id, None, Some(&sent)).unwrap();
            let sends = app
                .store
                .operations(mail)
                .unwrap()
                .iter()
                .filter(|o| matches!(o.kind, nomailer_core::model::OperationKind::Send(_)))
                .count();
            assert_eq!(sends, 0, "nothing is sent before the calendar write");
            assert_eq!(crate::held_invitations::count(app), 1, "held");
            crate::held_invitations::forget(app);
        });
    }

    #[test]
    fn a_reply_from_an_unpaired_account_goes_through_the_matching_mail_account() {
        with_app("ux81-reply", |app, dav| {
            let mail = add(app, "Mail", MAIL_URL, "ann@example.test");
            identify(app, mail, "ann@example.test");
            assert_eq!(reply_account(app, dav, "Ann@example.test"), Some(mail));
            assert_eq!(reply_account(app, dav, "carol@example.test"), None);
        });
    }

    #[test]
    fn my_addresses_includes_the_fallback_account_identities() {
        with_app("ux81-me", |app, dav| {
            let mail = add(app, "Mail", MAIL_URL, "ann@example.test");
            app.store
                .replace_identities(
                    mail,
                    &[
                        RemoteIdentity {
                            id: RemoteIdentityId("1".into()),
                            name: None,
                            email: "ann@example.test".into(),
                            text_signature: String::new(),
                            html_signature: String::new(),
                        },
                        RemoteIdentity {
                            id: RemoteIdentityId("2".into()),
                            name: None,
                            email: "ann.alias@example.test".into(),
                            text_signature: String::new(),
                            html_signature: String::new(),
                        },
                    ],
                )
                .unwrap();
            let unrelated = add(app, "Unrelated", MAIL_URL, "bob@example.test");
            identify(app, unrelated, "bob@example.test");
            let me = my_addresses(app, dav);
            assert!(me.iter().any(|m| m == "ann.alias@example.test"));
            assert!(!me.iter().any(|m| m == "bob@example.test"));
        });
    }
}

#[cfg(test)]
mod invitation_update_tests {
    //! Updates and cancellations of a meeting already in the calendar
    //! (card ux-84), through the shell's own functions with a temporary
    //! database: what the card is told, what is written through the queue
    //! and when a reply is queued. Synthetic messages on `example.test`.

    use super::*;
    use nomailer_core::backend::mail::{
        EmailSummary, MailboxRole, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
    };
    use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
    use nomailer_core::backend::pim::{
        ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, RemoteCollection,
        RemoteCollectionId, RemoteObject, RemoteObjectId,
    };
    use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
    use nomailer_core::model::{NewAccount, OperationKind};

    const MAIL_URL: &str = "https://mail.example.test/jmap";
    const DAV_URL: &str = "dav://dav.example.test/?cal=https%3A%2F%2Fdav.example.test%2Fu%2F&address=me%40example.test&via=manual&sched=none";
    const ZONE: &str = "Europe/Paris";

    /// The meeting as the organizer sends it; `extra` lines go into the
    /// event, `method` names the message.
    fn ics(
        method: &str,
        sequence: u32,
        stamp: &str,
        start: &str,
        room: &str,
        extra: &str,
    ) -> String {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nMETHOD:{method}\r\n\
             BEGIN:VEVENT\r\nUID:design-review@example.test\r\nDTSTAMP:{stamp}\r\nSEQUENCE:{sequence}\r\n\
             DTSTART;TZID=Europe/Paris:{start}\r\nDURATION:PT1H\r\nSUMMARY:Design review\r\n\
             LOCATION:{room}\r\n{extra}ORGANIZER;CN=Organizer:mailto:organizer@example.test\r\n\
             ATTENDEE;CN=Me;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.test\r\n\
             ATTENDEE;CN=Other;PARTSTAT=ACCEPTED:mailto:other@example.test\r\n\
             END:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    }

    fn message(ics: &str, method: &str) -> Vec<u8> {
        format!(
            "From: organizer@example.test\r\nTo: me@example.test\r\nSubject: Design review\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nSynthetic.\r\n\
             --b\r\nContent-Type: text/calendar; method={method}; charset=utf-8\r\n\r\n{ics}\r\n--b--\r\n"
        )
        .into_bytes()
    }

    struct Env {
        app: App,
        dir: std::path::PathBuf,
        mail: AccountId,
        /// The account that holds the calendar: the mail account itself,
        /// or a paired or unpaired calendars and contacts account.
        calendar: AccountId,
        next: std::cell::Cell<u32>,
    }

    impl Drop for Env {
        fn drop(&mut self) {
            crate::held_invitations::forget(&self.app);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// How the fake calendar server answers a write.
    #[derive(Clone, Copy)]
    enum Answer {
        Take,
        /// Refused, as a `403` or JMAP `invalidProperties`: not transient,
        /// so the queue fails the write and rolls it back.
        Refuse,
    }

    /// A calendar server that only takes or refuses writes.
    struct FakeServer {
        answer: Answer,
    }

    /// Server ids, unique across runs.
    static NEXT_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    impl FakeServer {
        fn write(&self) -> Result<(), MailError> {
            match self.answer {
                Answer::Take => Ok(()),
                Answer::Refuse => Err(MailError::Rejected("invalidProperties".into())),
            }
        }
    }

    impl PimBackend for FakeServer {
        fn pim_capabilities(&self, _kind: PimKind) -> Option<PimCapabilities> {
            Some(PimCapabilities {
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
            _kind: PimKind,
        ) -> Result<Vec<RemoteCollection>, MailError> {
            unreachable!("writes only")
        }

        async fn object_state(&mut self, _kind: PimKind) -> Result<SyncToken, MailError> {
            unreachable!("writes only")
        }

        async fn list_objects(
            &mut self,
            _kind: PimKind,
            _after: Option<&PageCursor>,
            _limit: u32,
        ) -> Result<ObjectPage, MailError> {
            unreachable!("writes only")
        }

        async fn get_objects(
            &mut self,
            _kind: PimKind,
            _ids: &[RemoteObjectId],
        ) -> Result<Vec<RemoteObject>, MailError> {
            unreachable!("writes only")
        }

        async fn object_changes(
            &mut self,
            _kind: PimKind,
            _since: &SyncToken,
        ) -> Result<ObjectChangesOutcome, MailError> {
            unreachable!("writes only")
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
            self.write()?;
            let n = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(RemoteObjectId(format!("event-{n}")))
        }

        async fn update_object(
            &mut self,
            _kind: PimKind,
            _id: &RemoteObjectId,
            _collections: Option<&[RemoteCollectionId]>,
            _patch: &Map<String, Value>,
            _notify: bool,
        ) -> Result<(), MailError> {
            self.write()
        }

        async fn set_collection_color(
            &mut self,
            _kind: PimKind,
            _id: &RemoteCollectionId,
            _color: &str,
        ) -> Result<(), MailError> {
            unreachable!("writes only")
        }

        async fn destroy_object(
            &mut self,
            _kind: PimKind,
            _id: &RemoteObjectId,
            _notify: bool,
        ) -> Result<(), MailError> {
            self.write()
        }
    }

    #[derive(Clone, Copy)]
    enum Kind {
        /// The mail account has calendars (JMAP).
        Own,
        /// A CalDAV account paired with the mail account.
        Paired,
        /// A CalDAV account paired with nothing.
        Unpaired,
    }

    impl Env {
        fn new(name: &str, kind: Kind) -> Self {
            let (app, dir) = crate::dev_server_account_settings_test::test_app(name);
            let add = |name: &str, url: &str, user: &str| {
                app.store
                    .create_account(&NewAccount {
                        name: name.into(),
                        session_url: url.into(),
                        username: user.into(),
                    })
                    .unwrap()
            };
            let mail = add("Mail", MAIL_URL, "me@example.test");
            app.store
                .replace_identities(
                    mail,
                    &[RemoteIdentity {
                        id: RemoteIdentityId("i".into()),
                        name: Some("Me".into()),
                        email: "me@example.test".into(),
                        text_signature: String::new(),
                        html_signature: String::new(),
                    }],
                )
                .unwrap();
            let mailbox = |id: &str, role| RemoteMailbox {
                id: RemoteMailboxId(id.into()),
                name: id.into(),
                parent: None,
                role: Some(role),
                can_hold_emails: true,
                total_emails: None,
                unread_emails: None,
                access: None,
            };
            app.store
                .replace_mailboxes(
                    mail,
                    &[
                        mailbox("in", MailboxRole::Inbox),
                        mailbox("drafts", MailboxRole::Drafts),
                        mailbox("sent", MailboxRole::Sent),
                    ],
                )
                .unwrap();
            let calendar = match kind {
                Kind::Own => mail,
                Kind::Paired | Kind::Unpaired => {
                    let dav = add("Calendar", DAV_URL, "me");
                    if matches!(kind, Kind::Paired) {
                        app.store
                            .set_account_pairing(dav, Some(mail), true)
                            .unwrap();
                    }
                    dav
                }
            };
            app.store
                .replace_collections(
                    calendar,
                    PimKind::Calendar,
                    &[RemoteCollection {
                        id: RemoteCollectionId("work".into()),
                        name: "Work".into(),
                        color: None,
                        sort_order: 0,
                        is_default: true,
                        is_visible: true,
                        may_write: true,
                        may_delete: true,
                        may_share: false,
                        share_with: None,
                    }],
                )
                .unwrap();
            Self {
                app,
                dir,
                mail,
                calendar,
                next: std::cell::Cell::new(0),
            }
        }

        /// A received message in the Inbox, its body downloaded.
        fn receive(&self, ics: &str, method: &str) -> i64 {
            let n = self.next.get() + 1;
            self.next.set(n);
            let remote = RemoteEmailId(format!("m{n}"));
            self.app
                .store
                .upsert_emails(
                    self.mail,
                    &[EmailSummary {
                        importance: Default::default(),
                        cc: Vec::new(),
                        id: remote.clone(),
                        mailboxes: vec![RemoteMailboxId("in".into())],
                        message_id: None,
                        thread_id: None,
                        references: Vec::new(),
                        subject: None,
                        from: Vec::new(),
                        to: Vec::new(),
                        received_at: Some(i64::from(n)),
                        keywords: Default::default(),
                        size: 1,
                        preview: None,
                        has_attachment: false,
                    }],
                )
                .unwrap();
            let id = self
                .app
                .store
                .email_by_remote(self.mail, &remote)
                .unwrap()
                .unwrap();
            self.app
                .store
                .set_raw_body(id, &message(ics, method), 1)
                .unwrap();
            id.0
        }

        fn load(&self, email: i64) -> InvitationDto {
            invitation_of(&self.app, email, ZONE).unwrap().unwrap()
        }

        /// Replies queued in the mail account once the calendar server has
        /// taken every write (card ux-86: a reply waits for its write).
        fn replies(&self) -> usize {
            self.run(Answer::Take);
            self.sends()
        }

        /// Replies queued in the mail account now.
        fn sends(&self) -> usize {
            self.app
                .store
                .operations(self.mail)
                .unwrap()
                .iter()
                .filter(|o| matches!(o.kind, OperationKind::Send(_)))
                .count()
        }

        /// Runs the calendar account's queue once against a server that
        /// takes or refuses every write, then releases the held replies, as
        /// the runner does.
        fn run(&self, answer: Answer) {
            let mut server = FakeServer { answer };
            block_on(ops::run_due(
                &mut server,
                &self.app.store,
                &SystemClock,
                self.calendar,
            ))
            .unwrap();
            crate::held_invitations::release(&self.app);
        }

        /// Queued calendar writes, with whether each asks the server to
        /// notify.
        fn writes(&self) -> Vec<bool> {
            self.app
                .store
                .operations(self.calendar)
                .unwrap()
                .iter()
                .filter_map(|o| match &o.kind {
                    OperationKind::SaveObject { notify, .. }
                    | OperationKind::DestroyObject { notify, .. } => Some(*notify),
                    _ => None,
                })
                .collect()
        }

        fn stored(&self, uid: &str) -> Option<StoredObject> {
            stored_by_uid(&self.app, self.calendar, uid)
        }

        fn meeting(&self) -> Map<String, Value> {
            self.stored("design-review@example.test")
                .unwrap()
                .effective()
        }
    }

    const ORIGINAL_STAMP: &str = "20271101T080000Z";
    const UPDATE_STAMP: &str = "20271103T080000Z";

    /// The user accepted the original invitation; the organizer then
    /// moved the meeting by an hour into another room (sequence 2).
    fn accepted_then_moved(env: &Env) -> (i64, i64) {
        let original = env.receive(
            &ics(
                "REQUEST",
                0,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                "",
            ),
            "REQUEST",
        );
        assert_eq!(
            env.load(original).freshness,
            None,
            "not in the calendar yet"
        );
        let answered = respond(&env.app, original, "accepted").unwrap();
        assert!(answered.reply_queued);
        assert_eq!(env.replies(), 1);
        assert_eq!(env.load(original).freshness, Some("same"));
        let update = env.receive(
            &ics(
                "REQUEST",
                2,
                UPDATE_STAMP,
                "20271126T150000",
                "Meeting room 3",
                "",
            ),
            "REQUEST",
        );
        (original, update)
    }

    fn room(body: &Map<String, Value>) -> Vec<String> {
        event::view(body).locations
    }

    fn my_answer(env: &Env) -> Option<ParticipationStatus> {
        invite::status_of(&env.meeting(), &["me@example.test".to_owned()])
    }

    fn update_calendar_applies_without_a_reply(kind: Kind, name: &str) {
        let env = Env::new(name, kind);
        let (original, update) = accepted_then_moved(&env);
        let before = env.meeting();
        let writes = env.writes().len();

        // Shown, not applied (invariant 7).
        let card = env.load(update);
        assert_eq!(card.freshness, Some("newer"));
        assert_eq!(card.changes, vec!["when", "where"]);
        let previous = card.previous.as_ref().unwrap();
        assert_eq!(previous.location.as_deref(), Some("Meeting room 2"));
        assert_eq!(card.my_status.as_deref(), Some("accepted"));
        assert_eq!(card.start.unwrap() - previous.start.unwrap(), 3_600_000);
        assert_eq!(env.meeting(), before);
        assert_eq!(env.writes().len(), writes);

        let done = respond(&env.app, update, "update").unwrap();
        assert!(!done.reply_queued);
        // Checked before `replies`, which runs the queue.
        assert!(!env.writes().is_empty());
        assert!(
            env.writes().iter().all(|n| !n),
            "never asks the server to notify"
        );
        assert_eq!(env.replies(), 1, "no reply for Update calendar");
        assert_eq!(room(&env.meeting()), vec!["Meeting room 3".to_owned()]);
        assert_eq!(env.meeting()["sequence"], serde_json::json!(2));
        assert_eq!(my_answer(&env), Some(ParticipationStatus::Accepted));
        assert_eq!(env.load(update).freshness, Some("same"));

        // The original message is now older and cannot be answered.
        let old = env.load(original);
        assert_eq!(old.freshness, Some("older"));
        assert!(respond(&env.app, original, "accepted").is_err());
        assert!(respond(&env.app, original, "declined").is_err());
        assert_eq!(room(&env.meeting()), vec!["Meeting room 3".to_owned()]);
        assert_eq!(env.replies(), 1);
    }

    #[test]
    fn update_calendar_applies_without_a_reply_for_every_kind_of_calendar() {
        update_calendar_applies_without_a_reply(Kind::Own, "ux84-own");
        update_calendar_applies_without_a_reply(Kind::Paired, "ux84-paired");
        update_calendar_applies_without_a_reply(Kind::Unpaired, "ux84-unpaired");
    }

    #[test]
    fn the_same_answer_applies_and_another_one_replies() {
        let env = Env::new("ux84-answers", Kind::Own);
        let (_, update) = accepted_then_moved(&env);
        let mut alerts = env.meeting();
        alerts.insert(
            "alerts".into(),
            serde_json::json!({"a": {"@type": "Alert", "trigger": {"@type": "OffsetTrigger", "offset": "-PT15M"}}}),
        );
        let id = env.stored("design-review@example.test").unwrap().id;
        ops::edit_object(&env.app.store, &SystemClock, id, alerts).unwrap();

        // Accept again: applied, nothing sent, the reminder kept.
        let same = respond(&env.app, update, "accepted").unwrap();
        assert!(!same.reply_queued);
        assert_eq!(env.replies(), 1);
        assert_eq!(room(&env.meeting()), vec!["Meeting room 3".to_owned()]);
        assert_eq!(event::view(&env.meeting()).alerts.len(), 1);
        // Again on the applied version: nothing written, nothing sent.
        let writes = env.writes().len();
        assert!(!respond(&env.app, update, "accepted").unwrap().reply_queued);
        assert_eq!(env.writes().len(), writes);
        assert_eq!(env.replies(), 1);
        // A different answer is told to the organizer.
        assert!(respond(&env.app, update, "tentative").unwrap().reply_queued);
        assert_eq!(env.replies(), 2);
        assert_eq!(my_answer(&env), Some(ParticipationStatus::Tentative));
        // Decline removes the meeting and replies.
        assert!(respond(&env.app, update, "declined").unwrap().reply_queued);
        assert_eq!(env.replies(), 3);
        assert!(env.stored("design-review@example.test").is_none());
    }

    #[test]
    fn an_update_without_a_visible_change_waits_for_the_user() {
        let env = Env::new("ux84-invisible", Kind::Own);
        let original = env.receive(
            &ics(
                "REQUEST",
                0,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                "",
            ),
            "REQUEST",
        );
        respond(&env.app, original, "accepted").unwrap();
        let bumped = env.receive(
            &ics(
                "REQUEST",
                1,
                UPDATE_STAMP,
                "20271126T140000",
                "Meeting room 2",
                "",
            ),
            "REQUEST",
        );
        let writes = env.writes().len();
        let card = env.load(bumped);
        assert_eq!(card.freshness, Some("newer"));
        assert!(card.changes.is_empty());
        assert_eq!(env.writes().len(), writes, "loading writes nothing");
        assert_eq!(
            env.meeting()
                .get("sequence")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            0
        );
        assert!(!respond(&env.app, bumped, "update").unwrap().reply_queued);
        assert_eq!(env.meeting()["sequence"], serde_json::json!(1));
        assert_eq!(env.replies(), 1);
    }

    #[test]
    fn a_cancellation_removes_only_its_meeting_and_sends_nothing() {
        let env = Env::new("ux84-cancel", Kind::Paired);
        let (_, update) = accepted_then_moved(&env);
        respond(&env.app, update, "update").unwrap();
        // Another meeting of the same organizer, another uid.
        let other_ics = ics(
            "REQUEST",
            0,
            ORIGINAL_STAMP,
            "20271127T140000",
            "Room 9",
            "",
        )
        .replace("design-review@", "other-meeting@");
        let other = env.receive(&other_ics, "REQUEST");
        respond(&env.app, other, "accepted").unwrap();
        let replies = env.replies();

        // A cancellation older than the calendar's version is refused.
        let stale = env.receive(
            &ics(
                "CANCEL",
                1,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                "",
            ),
            "CANCEL",
        );
        assert_eq!(env.load(stale).freshness, Some("older"));
        assert!(respond(&env.app, stale, "remove").is_err());
        assert!(env.stored("design-review@example.test").is_some());

        let cancel = env.receive(
            &ics(
                "CANCEL",
                3,
                "20271104T080000Z",
                "20271126T150000",
                "Meeting room 3",
                "STATUS:CANCELLED\r\n",
            ),
            "CANCEL",
        );
        let card = env.load(cancel);
        assert_eq!(card.method, "CANCEL");
        assert_eq!(card.freshness, Some("newer"));
        assert!(card.event_id.is_some());
        // Not an answer: the invitation answers are refused for it.
        assert!(respond(&env.app, cancel, "accepted").is_err());
        assert!(respond(&env.app, cancel, "update").is_err());
        assert!(env.stored("design-review@example.test").is_some());

        assert!(!respond(&env.app, cancel, "remove").unwrap().reply_queued);
        assert!(env.stored("design-review@example.test").is_none());
        assert!(env.stored("other-meeting@example.test").is_some());
        assert!(!env.writes().is_empty());
        assert!(env.writes().iter().all(|n| !n));
        assert_eq!(env.replies(), replies, "removing sends nothing");
        assert!(env.load(cancel).event_id.is_none());
        // Remove on a REQUEST is refused.
        assert!(respond(&env.app, other, "remove").is_err());
    }

    #[test]
    fn a_cancelled_occurrence_is_excluded_not_the_series() {
        let env = Env::new("ux84-occurrence", Kind::Own);
        let weekly = "RRULE:FREQ=WEEKLY;COUNT=5\r\n";
        let original = env.receive(
            &ics(
                "REQUEST",
                0,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                weekly,
            ),
            "REQUEST",
        );
        respond(&env.app, original, "accepted").unwrap();
        let cancel = env.receive(
            &ics(
                "CANCEL",
                1,
                UPDATE_STAMP,
                "20271203T140000",
                "Meeting room 2",
                "RECURRENCE-ID;TZID=Europe/Paris:20271203T140000\r\n",
            ),
            "CANCEL",
        );
        let card = env.load(cancel);
        assert_eq!(card.recurrence_id.as_deref(), Some("2027-12-03T14:00:00"));
        assert_eq!(card.freshness, Some("newer"));
        respond(&env.app, cancel, "remove").unwrap();
        let series = env.meeting();
        assert_eq!(
            series["recurrenceOverrides"]["2027-12-03T14:00:00"]["excluded"],
            serde_json::json!(true)
        );
        assert_eq!(env.replies(), 1);
    }

    #[test]
    fn an_invitation_to_one_occurrence_is_not_compared() {
        let env = Env::new("ux84-one", Kind::Own);
        let weekly = "RRULE:FREQ=WEEKLY;COUNT=5\r\n";
        let original = env.receive(
            &ics(
                "REQUEST",
                0,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                weekly,
            ),
            "REQUEST",
        );
        respond(&env.app, original, "accepted").unwrap();
        let one = env.receive(
            &ics(
                "REQUEST",
                1,
                UPDATE_STAMP,
                "20271203T150000",
                "Meeting room 2",
                "RECURRENCE-ID;TZID=Europe/Paris:20271203T140000\r\n",
            ),
            "REQUEST",
        );
        assert_eq!(env.load(one).freshness, None);
        assert!(respond(&env.app, one, "update").is_err());
        // Answering it would replace or delete the whole series: refused.
        assert!(respond(&env.app, one, "accepted").is_err());
        assert!(respond(&env.app, one, "declined").is_err());
        assert!(event::is_recurring(&env.meeting()));
        assert_eq!(env.replies(), 1);
    }

    const UID: &str = "design-review@example.test";

    fn invitation(env: &Env) -> i64 {
        env.receive(
            &ics(
                "REQUEST",
                0,
                ORIGINAL_STAMP,
                "20271126T140000",
                "Meeting room 2",
                "",
            ),
            "REQUEST",
        )
    }

    const KINDS: [(Kind, &str); 3] = [
        (Kind::Own, "own"),
        (Kind::Paired, "paired"),
        (Kind::Unpaired, "unpaired"),
    ];

    /// Card ux-86: a reply waits for the calendar write, and a write the
    /// server refuses (rolled back) sends no reply at all.
    #[test]
    fn a_refused_answer_sends_no_reply() {
        for (kind, name) in KINDS {
            let env = Env::new(&format!("ux86-refused-{name}"), kind);
            let email = invitation(&env);
            assert!(respond(&env.app, email, "accepted").unwrap().reply_queued);
            assert_eq!(env.sends(), 0, "{name}: waits for the write");
            env.run(Answer::Refuse);
            assert_eq!(env.sends(), 0, "{name}: the refused answer is not sent");
            assert_eq!(crate::held_invitations::count(&env.app), 0, "{name}");
            // Accepted again, and the server takes it: one reply.
            respond(&env.app, email, "accepted").unwrap();
            env.run(Answer::Take);
            assert_eq!(env.sends(), 1, "{name}");
            // Tentative and Decline of the stored meeting, refused: the
            // meeting stays accepted and nothing more is sent.
            for answer in ["tentative", "declined"] {
                assert!(respond(&env.app, email, answer).unwrap().reply_queued);
                assert_eq!(env.sends(), 1, "{name} {answer}: waits");
                env.run(Answer::Refuse);
                assert_eq!(env.sends(), 1, "{name} {answer}: not sent");
                assert_eq!(
                    my_answer(&env),
                    Some(ParticipationStatus::Accepted),
                    "{name} {answer}: rolled back"
                );
            }
            assert_eq!(crate::held_invitations::count(&env.app), 0, "{name}");
        }
    }

    /// The reply goes out once when the write is taken, also when the app
    /// restarts between the answer and the write.
    #[test]
    fn a_written_answer_sends_one_reply_across_a_restart() {
        for (kind, name) in KINDS {
            let env = Env::new(&format!("ux86-restart-{name}"), kind);
            let email = invitation(&env);
            respond(&env.app, email, "tentative").unwrap();
            crate::held_invitations::release(&env.app);
            assert_eq!(env.sends(), 0, "{name}");
            // A restart: the held reply is read back from the file.
            crate::held_invitations::forget(&env.app);
            env.run(Answer::Take);
            assert_eq!(env.sends(), 1, "{name}: one reply");
            crate::held_invitations::release(&env.app);
            assert_eq!(env.sends(), 1, "{name}: sent once");
            // Decline, taken: the meeting is gone and one more reply.
            respond(&env.app, email, "declined").unwrap();
            crate::held_invitations::forget(&env.app);
            assert_eq!(env.sends(), 1, "{name}");
            env.run(Answer::Take);
            assert_eq!(env.sends(), 2, "{name}");
            assert!(env.stored(UID).is_none(), "{name}");
        }
    }

    /// Answers that write nothing to the calendar are sent at once, as
    /// before: declining a meeting that is not in the calendar, and a
    /// proposed new time.
    #[test]
    fn answers_without_a_calendar_write_are_sent_at_once() {
        let env = Env::new("ux86-no-write", Kind::Paired);
        let email = invitation(&env);
        assert!(respond(&env.app, email, "declined").unwrap().reply_queued);
        assert_eq!(env.sends(), 1);
        assert!(env.writes().is_empty());
        let (start, end) = (1_811_768_400_000, 1_811_772_000_000);
        let answer = itip::Answer::Counter {
            start: start / 1000,
            end: end / 1000,
        };
        let r = received(&env.app, email).unwrap().unwrap();
        assert!(queue_reply(&env.app, &r, &answer).unwrap());
        assert_eq!(env.sends(), 2);
        assert_eq!(crate::held_invitations::count(&env.app), 0);
    }

    /// A server that sends the user's reply itself gets no iMIP reply for
    /// a change to its stored copy, written or refused.
    #[test]
    fn a_server_that_replies_gets_no_mail_reply() {
        let env = Env::new("ux86-server-replies", Kind::Own);
        let email = invitation(&env);
        respond(&env.app, email, "accepted").unwrap();
        env.run(Answer::Take);
        assert_eq!(env.sends(), 1, "a copy the app adds is answered by mail");
        env.app
            .settings
            .update(|s| s.server_reply_accounts.push(env.calendar.0))
            .unwrap();
        for answer in [Answer::Refuse, Answer::Take] {
            assert!(respond(&env.app, email, "tentative").unwrap().reply_queued);
            env.run(answer);
            assert_eq!(env.sends(), 1);
            assert_eq!(crate::held_invitations::count(&env.app), 0);
        }
        assert_eq!(my_answer(&env), Some(ParticipationStatus::Tentative));
    }

    /// The answer given from the event in the calendar waits the same way.
    #[test]
    fn an_answer_from_the_calendar_waits_for_its_write() {
        for (kind, name) in KINDS {
            let env = Env::new(&format!("ux86-event-{name}"), kind);
            let email = invitation(&env);
            respond(&env.app, email, "accepted").unwrap();
            env.run(Answer::Take);
            assert_eq!(env.sends(), 1, "{name}");
            let id = env.stored(UID).unwrap().id.0;
            let answered = answer_event(&env.app, id, "tentative").unwrap();
            assert!(answered.reply_queued, "{name}");
            assert_eq!(env.sends(), 1, "{name}: waits");
            env.run(Answer::Refuse);
            assert_eq!(env.sends(), 1, "{name}: refused, not sent");
            assert_eq!(my_answer(&env), Some(ParticipationStatus::Accepted));
            answer_event(&env.app, id, "tentative").unwrap();
            env.run(Answer::Take);
            assert_eq!(env.sends(), 2, "{name}: taken, sent");
            assert_eq!(my_answer(&env), Some(ParticipationStatus::Tentative));
        }
    }

    /// Answers changed before the write is made share that write, which
    /// carries only the last one: one reply, not one per answer.
    #[test]
    fn answers_changed_before_the_write_send_one_reply() {
        for (kind, name) in KINDS {
            let env = Env::new(&format!("ux86-changed-{name}"), kind);
            let email = invitation(&env);
            for answer in ["accepted", "tentative", "accepted"] {
                respond(&env.app, email, answer).unwrap();
            }
            assert_eq!(env.writes().len(), 1, "{name}: one write");
            assert_eq!(crate::held_invitations::count(&env.app), 1, "{name}");
            env.run(Answer::Take);
            assert_eq!(env.sends(), 1, "{name}: one reply");
            assert_eq!(my_answer(&env), Some(ParticipationStatus::Accepted));
        }
    }

    /// A copy the queue refused and removed before its reply was held
    /// sends nothing; only a Decline of a meeting the server never had is
    /// sent at once.
    #[test]
    fn a_copy_already_gone_sends_no_acceptance() {
        use crate::held_invitations::{ReplyHold, hold_reply};
        let env = Env::new("ux86-gone", Kind::Own);
        let email = invitation(&env);
        let r = received(&env.app, email).unwrap().unwrap();
        let me = replier(&r).unwrap().unwrap();
        let gone = ObjectId(i64::MAX);
        let body = &r.invitation.body;
        let accepted = ParticipationStatus::Accepted;
        let declined = ParticipationStatus::Declined;
        assert_eq!(
            hold_reply(&env.app, env.mail, gone, body, &me, &accepted, false),
            Ok(ReplyHold::Dropped)
        );
        assert_eq!(
            hold_reply(&env.app, env.mail, gone, body, &me, &declined, true),
            Ok(ReplyHold::SendNow)
        );
        reply_after_write(&env.app, env.mail, gone, body, &me, &accepted, false).unwrap();
        assert_eq!(env.sends(), 0);
        reply_after_write(&env.app, env.mail, gone, body, &me, &declined, true).unwrap();
        assert_eq!(env.sends(), 1);
        assert_eq!(crate::held_invitations::count(&env.app), 0);
    }

    fn refused(id: i64, uid: &str) -> RefusedPimDto {
        RefusedPimDto {
            id,
            account_id: 3,
            at: 0,
            item: "event",
            action: "accept",
            object_id: None,
            collection_id: None,
            uid: Some(uid.into()),
            title: String::new(),
            start: None,
            organizer: None,
            reason: "permission",
            open: false,
        }
    }

    #[test]
    fn a_message_window_sees_only_the_refused_answers_of_its_meeting() {
        let all = || vec![refused(1, "a@x"), refused(2, "b@x"), refused(3, "a@x")];
        let ids = |v: Vec<RefusedPimDto>| v.iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(
            ids(narrowed_to_meeting(all(), 3, 3, Some("a@x"))),
            vec![1, 3]
        );
        // Another account than the meeting's, or a meeting without a uid: nothing.
        assert!(narrowed_to_meeting(all(), 3, 4, Some("a@x")).is_empty());
        assert!(narrowed_to_meeting(all(), 3, 3, None).is_empty());
    }
}
