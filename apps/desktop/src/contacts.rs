//! Commands for contacts (P3-11): address books, cards, groups and
//! recipient suggestions. Reads come from the local store (invariant 1);
//! every write goes through the operation queue (invariant 2) and wakes the
//! runner, which sends it when the server is reachable.

use std::sync::Arc;

use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::AccountId;
use nomailer_core::pim::contact::{
    self, Birthday, ContactInput, ContactView, EntryInput, PhotoChange,
};
use nomailer_core::pim::ops::{self, PimError};
use nomailer_core::pim::photos;
use nomailer_core::pim::{
    self, CollectionId, ObjectId, PimStore, StoredObject, Suggestion, SuggestionKind,
};
use nomailer_core::shell::Store;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use tauri::State;

use crate::mail::{App, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = State<'a, Arc<App>>;

fn pim_error(e: &PimError) -> String {
    match e {
        PimError::Store(e) => store_error(e),
        PimError::NotFound => "This contact no longer exists. Refresh the list.".to_owned(),
        PimError::ReadOnly => "This address book cannot be changed.".to_owned(),
        PimError::Invalid(why) => (*why).to_owned(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressBookDto {
    id: i64,
    name: String,
    is_default: bool,
    may_write: bool,
    /// The user may share the address book (cards p4-16, p4-17).
    can_share: bool,
    /// Cards that are not groups.
    contacts: u32,
    groups: Vec<GroupRowDto>,
    /// The user created it and the server has not confirmed it yet
    /// (card ux-80): "Creating…".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    creating: bool,
    /// Its create waits for the server (offline).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    waiting: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRowDto {
    id: i64,
    name: String,
    members: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactRowDto {
    id: i64,
    name: String,
    /// For sorting by first or last name; empty when the card has none.
    given: String,
    surname: String,
    /// Title and organization, or the first address.
    subtitle: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    /// Kept when an entry is edited so unmodelled properties survive.
    #[serde(default)]
    key: Option<String>,
    /// `work`, `home`, `mobile` or `other`.
    label: String,
    value: String,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct BirthdayDto {
    day: u8,
    month: u8,
    year: Option<u16>,
}

/// What the contact form sends.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactInputDto {
    given: String,
    surname: String,
    title: String,
    organization: String,
    emails: Vec<EntryDto>,
    phones: Vec<EntryDto>,
    addresses: Vec<EntryDto>,
    birthday: Option<BirthdayDto>,
    notes: String,
    /// The photo was changed in the form (card p4-22); `photo` is then the
    /// new `data:` URI, or `None` to remove it.
    #[serde(default)]
    photo_changed: bool,
    #[serde(default)]
    photo: Option<String>,
}

impl From<EntryDto> for EntryInput {
    fn from(e: EntryDto) -> Self {
        Self {
            key: e.key,
            label: e.label,
            value: e.value,
        }
    }
}

impl From<ContactInputDto> for ContactInput {
    fn from(d: ContactInputDto) -> Self {
        Self {
            given: d.given,
            surname: d.surname,
            title: d.title,
            organization: d.organization,
            emails: d.emails.into_iter().map(Into::into).collect(),
            phones: d.phones.into_iter().map(Into::into).collect(),
            addresses: d.addresses.into_iter().map(Into::into).collect(),
            birthday: d.birthday.map(|b| Birthday {
                day: b.day,
                month: b.month,
                year: b.year,
            }),
            notes: d.notes,
            photo: match (d.photo_changed, d.photo) {
                (false, _) => PhotoChange::Keep,
                (true, Some(uri)) => PhotoChange::Set(uri),
                (true, None) => PhotoChange::Remove,
            },
        }
    }
}

/// A card as the detail pane and the form show it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactDto {
    id: i64,
    account_id: i64,
    is_group: bool,
    display_name: String,
    given: String,
    surname: String,
    title: String,
    organization: String,
    emails: Vec<EntryDto>,
    phones: Vec<EntryDto>,
    addresses: Vec<EntryDto>,
    birthday: Option<BirthdayDto>,
    notes: String,
    /// For a group, the member cards.
    members: Vec<ContactRowDto>,
    /// The address books it is in.
    book_ids: Vec<i64>,
    may_write: bool,
    /// A change has not reached the server yet.
    pending: bool,
    /// The photo as a `data:` URI (card p4-22); `None` without one, or
    /// before the next sync caches it.
    photo: Option<String>,
}

fn subtitle(v: &ContactView) -> String {
    let work: Vec<&str> = v
        .titles
        .iter()
        .chain(v.organizations.iter())
        .map(String::as_str)
        .collect();
    if work.is_empty() {
        v.emails
            .first()
            .map(|e| e.address.clone())
            .filter(|a| *a != v.display_name)
            .unwrap_or_default()
    } else {
        work.join(" · ")
    }
}

fn row(o: &StoredObject) -> ContactRowDto {
    let v = contact::view(&o.effective());
    ContactRowDto {
        id: o.id.0,
        subtitle: subtitle(&v),
        given: v.given_name.unwrap_or_default(),
        surname: v.surname.unwrap_or_default(),
        name: v.display_name,
    }
}

fn entry(key: &str, label: &'static str, value: &str) -> EntryDto {
    EntryDto {
        key: Some(key.to_owned()),
        label: label.to_owned(),
        value: value.to_owned(),
    }
}

fn contact_dto(app: &App, o: &StoredObject) -> Result<ContactDto, String> {
    let v = contact::view(&o.effective());
    let known = app
        .store
        .collections(o.account, PimKind::Contacts)
        .map_err(|e| store_error(&e))?;
    let may_write = !o.collections.is_empty()
        && o.collections
            .iter()
            .all(|c| known.iter().any(|k| k.id == *c && k.may_write));
    let members = if v.is_group {
        pim::group_members(&app.store, o)
            .map_err(|e| store_error(&e))?
            .iter()
            .map(row)
            .collect()
    } else {
        Vec::new()
    };
    Ok(ContactDto {
        id: o.id.0,
        account_id: o.account.0,
        is_group: v.is_group,
        given: v.given_name.clone().unwrap_or_default(),
        surname: v.surname.clone().unwrap_or_default(),
        title: v.titles.first().cloned().unwrap_or_default(),
        organization: v.organizations.first().cloned().unwrap_or_default(),
        emails: v
            .emails
            .iter()
            .map(|e| entry(&e.key, contact::label_of(&e.contexts, &[]), &e.address))
            .collect(),
        phones: v
            .phones
            .iter()
            .map(|p| entry(&p.key, contact::label_of(&[], &p.features), &p.number))
            .collect(),
        addresses: v
            .addresses
            .iter()
            .map(|a| entry(&a.key, contact::label_of(&a.contexts, &[]), &a.text))
            .collect(),
        birthday: v.birthday.map(|b| BirthdayDto {
            day: b.day,
            month: b.month,
            year: b.year,
        }),
        notes: v.notes.join("\n"),
        photo: photos::data_uri(&app.store, o.account, v.photo.as_ref())
            .map_err(|e| store_error(&e))?,
        display_name: v.display_name,
        members,
        book_ids: o.collections.iter().map(|c| c.0).collect(),
        may_write,
        pending: o.remote_id.is_none() || !o.patch.is_empty(),
    })
}

/// The photos of the stored cards that list these addresses, keyed by the
/// address in lower case (card p4-22): the message list's and the reading
/// pane's avatars. Reads only the store.
#[tauri::command]
pub fn contact_photos(
    app: AppState<'_>,
    addresses: Vec<String>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let accounts: Vec<AccountId> = app
        .store
        .accounts()
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|a| a.id)
        .collect();
    let addresses: Vec<String> = addresses.into_iter().take(500).collect();
    photos::for_addresses(&app.store, &accounts, &addresses).map_err(|e| store_error(&e))
}

fn wake(app: &App, account: AccountId) {
    crate::mail::wake_account(app, account);
}

fn stored(app: &App, id: i64) -> Result<StoredObject, String> {
    match app
        .store
        .object(ObjectId(id))
        .map_err(|e| store_error(&e))?
    {
        Some(o) if !o.deleted => Ok(o),
        _ => Err(pim_error(&PimError::NotFound)),
    }
}

/// The address books of an account with their groups. Empty when the
/// account's server offers no contacts.
#[tauri::command]
pub fn list_address_books(
    app: AppState<'_>,
    account_id: i64,
) -> Result<Vec<AddressBookDto>, String> {
    let account = AccountId(account_id);
    let books = app
        .store
        .collections(account, PimKind::Contacts)
        .map_err(|e| store_error(&e))?;
    let waiting = crate::collections::waiting(&app, account);
    let mut out = Vec::new();
    for b in books {
        let objects = app
            .store
            .objects(account, PimKind::Contacts, Some(b.id))
            .map_err(|e| store_error(&e))?;
        let mut contacts = 0;
        let mut groups = Vec::new();
        for o in &objects {
            let v = contact::view(&o.effective());
            if v.is_group {
                groups.push(GroupRowDto {
                    id: o.id.0,
                    members: u32::try_from(v.members.len()).unwrap_or(u32::MAX),
                    name: v.display_name,
                });
            } else {
                contacts += 1;
            }
        }
        out.push(AddressBookDto {
            creating: b.is_new(),
            waiting: waiting.contains(&b.id),
            id: b.id.0,
            name: b.name,
            is_default: b.is_default,
            may_write: b.may_write,
            can_share: b.may_share,
            contacts,
            groups,
        });
    }
    Ok(out)
}

/// The individual cards of one address book, by name, optionally filtered by
/// words that must all occur in a name, address or organization.
#[tauri::command]
pub fn list_contacts(
    app: AppState<'_>,
    account_id: i64,
    book_id: i64,
    query: String,
) -> Result<Vec<ContactRowDto>, String> {
    let account = AccountId(account_id);
    let book = CollectionId(book_id);
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let objects = if words.is_empty() {
        app.store
            .objects(account, PimKind::Contacts, Some(book))
            .map_err(|e| store_error(&e))?
    } else {
        app.store
            .search_contacts(account, &words, 5000)
            .map_err(|e| store_error(&e))?
            .into_iter()
            .filter(|o| o.collections.contains(&book))
            .collect()
    };
    Ok(objects
        .iter()
        .filter(|o| !contact::view(&o.effective()).is_group)
        .map(row)
        .collect())
}

#[tauri::command]
pub fn get_contact(app: AppState<'_>, contact_id: i64) -> Result<ContactDto, String> {
    contact_dto(&app, &stored(&app, contact_id)?)
}

/// The card with this email address in any of the account's address books,
/// for the sender card in the reading pane.
#[tauri::command]
pub fn find_contact(
    app: AppState<'_>,
    account_id: i64,
    email: String,
) -> Result<Option<ContactDto>, String> {
    let wanted = email.trim().to_lowercase();
    if wanted.is_empty() {
        return Ok(None);
    }
    let found = app
        .store
        .search_contacts(AccountId(account_id), std::slice::from_ref(&wanted), 20)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .find(|o| {
            let v = contact::view(&o.effective());
            !v.is_group && v.emails.iter().any(|e| e.address.to_lowercase() == wanted)
        });
    found.map(|o| contact_dto(&app, &o)).transpose()
}

#[tauri::command]
pub fn create_contact(
    app: AppState<'_>,
    account_id: i64,
    book_id: i64,
    input: ContactInputDto,
) -> Result<i64, String> {
    let account = AccountId(account_id);
    let body = contact::apply_input(&Map::new(), &input.into()).map_err(str::to_owned)?;
    let id = ops::create_object(
        &app.store,
        &OsRandom,
        &SystemClock,
        account,
        PimKind::Contacts,
        &[CollectionId(book_id)],
        body,
    )
    .map_err(|e| pim_error(&e))?;
    wake(&app, account);
    Ok(id.0)
}

#[tauri::command]
pub fn update_contact(
    app: AppState<'_>,
    contact_id: i64,
    input: ContactInputDto,
) -> Result<(), String> {
    let object = stored(&app, contact_id)?;
    let body = contact::apply_input(&object.effective(), &input.into()).map_err(str::to_owned)?;
    ops::edit_object(&app.store, &SystemClock, object.id, body).map_err(|e| pim_error(&e))?;
    wake(&app, object.account);
    Ok(())
}

/// Deletes a contact or a group (members stay contacts).
#[tauri::command]
pub fn delete_contact(app: AppState<'_>, contact_id: i64) -> Result<(), String> {
    let object = stored(&app, contact_id)?;
    ops::delete_object(&app.store, &SystemClock, object.id).map_err(|e| pim_error(&e))?;
    wake(&app, object.account);
    Ok(())
}

#[tauri::command]
pub fn create_group(
    app: AppState<'_>,
    account_id: i64,
    book_id: i64,
    name: String,
) -> Result<i64, String> {
    let account = AccountId(account_id);
    if name.trim().is_empty() {
        return Err("Enter a name for the group.".to_owned());
    }
    let id = ops::create_object(
        &app.store,
        &OsRandom,
        &SystemClock,
        account,
        PimKind::Contacts,
        &[CollectionId(book_id)],
        contact::group_body(&name),
    )
    .map_err(|e| pim_error(&e))?;
    wake(&app, account);
    Ok(id.0)
}

#[tauri::command]
pub fn rename_group(app: AppState<'_>, group_id: i64, name: String) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Enter a name for the group.".to_owned());
    }
    let group = stored(&app, group_id)?;
    let body = contact::rename_group(&group.effective(), &name);
    ops::edit_object(&app.store, &SystemClock, group.id, body).map_err(|e| pim_error(&e))?;
    wake(&app, group.account);
    Ok(())
}

/// Sets the members of a group to exactly these cards. Members are named by
/// `uid`, so the cards must be stored.
#[tauri::command]
pub fn set_group_members(
    app: AppState<'_>,
    group_id: i64,
    member_ids: Vec<i64>,
) -> Result<(), String> {
    let group = stored(&app, group_id)?;
    let mut uids = Vec::new();
    for id in member_ids {
        let m = stored(&app, id)?;
        if !uids.contains(&m.uid) {
            uids.push(m.uid);
        }
    }
    let body = contact::set_members(&group.effective(), &uids);
    ops::edit_object(&app.store, &SystemClock, group.id, body).map_err(|e| pim_error(&e))?;
    wake(&app, group.account);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionDto {
    /// `contact`, `group` or `recent`.
    kind: &'static str,
    name: Option<String>,
    email: String,
    detail: Option<String>,
    /// For a group, one address per member.
    members: Vec<crate::commands::AddressDto>,
}

impl From<Suggestion> for SuggestionDto {
    fn from(s: Suggestion) -> Self {
        Self {
            kind: match s.kind {
                SuggestionKind::Contact => "contact",
                SuggestionKind::Group => "group",
                SuggestionKind::Recent => "recent",
                SuggestionKind::Directory => "directory",
                SuggestionKind::List => "list",
            },
            name: s.name,
            email: s.email,
            detail: s.detail,
            members: s
                .members
                .into_iter()
                .map(crate::commands::AddressDto::from)
                .collect(),
        }
    }
}

/// Recipient autocomplete: contacts, groups and recent correspondents of the
/// account, from the local store only.
#[tauri::command]
pub fn suggest_recipients(
    app: AppState<'_>,
    account_id: i64,
    query: String,
) -> Result<Vec<SuggestionDto>, String> {
    let account = AccountId(account_id);
    let mut own: Vec<String> = app
        .store
        .identities(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|i| i.email.to_lowercase())
        .collect();
    if let Some(a) = app.store.account(account).map_err(|e| store_error(&e))? {
        own.push(a.username.to_lowercase());
    }
    Ok(
        pim::suggest_recipients(&app.store, account, &query, &own, 8)
            .map_err(|e| store_error(&e))?
            .into_iter()
            .map(SuggestionDto::from)
            .collect(),
    )
}

/// Stops suggesting a recent address in the recipient autocomplete until mail
/// naming it arrives again (card ux-95, D89). A preference of this device:
/// kept in the local store, never sent to a server, so it does not go through
/// the queue.
#[tauri::command]
pub fn dismiss_suggestion(app: AppState<'_>, account_id: i64, email: String) -> Result<(), String> {
    use nomailer_core::shell::Clock;
    app.store
        .dismiss_suggestion(
            AccountId(account_id),
            &email,
            crate::platform::SystemClock.now_unix_millis() / 1000,
        )
        .map_err(|e| store_error(&e))
}

/// The newest messages to or from the card's addresses, from the local
/// store.
#[tauri::command]
pub fn contact_recent_mail(
    app: AppState<'_>,
    contact_id: i64,
    limit: u32,
) -> Result<Vec<crate::commands::EmailRowDto>, String> {
    nomailer_core::pim::related::recent_mail(&app.store, ObjectId(contact_id), limit.min(50))
        .map(|list| list.into_iter().map(Into::into).collect())
        .map_err(|e| store_error(&e))
}

/// The next occurrence of each event the card's addresses organize or attend,
/// from the local store.
#[tauri::command]
pub fn contact_upcoming_events(
    app: AppState<'_>,
    contact_id: i64,
    zone: String,
    limit: u32,
) -> Result<Vec<crate::search::EventHitDto>, String> {
    use nomailer_core::shell::Clock;
    let now = crate::platform::SystemClock.now_unix_millis() / 1000;
    nomailer_core::pim::related::upcoming_events(
        &app.store,
        ObjectId(contact_id),
        now,
        &zone,
        limit.min(50) as usize,
    )
    .map(|list| list.into_iter().map(Into::into).collect())
    .map_err(|e| store_error(&e))
}
