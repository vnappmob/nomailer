//! The web shell: the nomailer core packaged for the browser.
//!
//! The UI's web bridge (`ui/src/bridge/web.ts`) calls these functions. Each
//! mirrors a desktop command and returns JSON text in the same shape; an
//! error rejects with user-facing text. Queries read only the in-memory
//! store (invariant 1); writes go through the operation queue (invariant 2).
//! See the architecture document, "P4: web shell foundation".

// Unit tests run natively against the in-memory store and may unwrap.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod app;
mod dto;
mod files;
mod log;
mod oauth;
mod pim;
mod push;
mod settings;
mod shell;
mod templates;

use nomailer_core::backend::mail::Keyword;
use nomailer_core::compose::ReplyMode;
use nomailer_core::housekeeping;
use nomailer_core::model::{
    AccountId, AttachmentId, DraftId, EmailId, IdentityId, ListSort, MailboxId, OperationId,
    SearchFilters,
};
use nomailer_core::pim::SuggestionKind;
use nomailer_core::queue::{self, QueueError};
use nomailer_core::shell::Store;
use nomailer_core::shell::log::{Level, Log};
use serde::Serialize;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

use crate::app::{app, queue_error, store_error};
use crate::dto::{
    AccountDto, AddressDto, DraftAttachmentDto, DraftDto, DraftFieldsDto, FailedChangeDto,
    IdentityDto, MessageDto, OlderDto, OutboxDto, SignatureStateDto, SyncReportDto,
};
use crate::shell::{BrowserClock, BrowserRandom};

type Answer = Result<String, JsValue>;

fn json(value: &impl Serialize) -> Answer {
    serde_json::to_string(value).map_err(|_| JsValue::from_str("NoMailer hit an internal error."))
}

fn fail(message: String) -> JsValue {
    JsValue::from_str(&message)
}

/// A rejection that carries the kind of the error (card ux-05): an object
/// `{kind, message}`, which the web bridge turns into a `BridgeError`.
fn fail_with(failure: app::Failure) -> JsValue {
    let object = js_sys::Object::new();
    // Setting a property on a fresh plain object cannot fail.
    let _ = js_sys::Reflect::set(&object, &"kind".into(), &failure.kind.as_str().into());
    let _ = js_sys::Reflect::set(&object, &"message".into(), &failure.message.into());
    object.into()
}

/// Local ids travel as JavaScript numbers; every id the store issues is far
/// below 2^53, so the conversion is exact.
#[allow(clippy::cast_possible_truncation)]
fn id(value: f64) -> i64 {
    value as i64
}

/// Runs a queue command, then starts the runner.
fn queued(result: Result<(), QueueError>) -> Answer {
    result.map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app());
    json(&())
}

/// Returns the version of the core.
#[wasm_bindgen(js_name = coreVersion)]
#[must_use]
pub fn core_version() -> String {
    nomailer_core::version().to_owned()
}

#[wasm_bindgen(js_name = listAccounts)]
pub fn list_accounts() -> Answer {
    let app = app();
    let mut list = app.store.accounts().map_err(|e| fail(store_error(&e)))?;
    // In the order the user chose (card ux-38, D50).
    let order = app
        .store
        .account_order()
        .map_err(|e| fail(store_error(&e)))?;
    list.sort_by_key(|a| {
        order
            .iter()
            .position(|id| *id == a.id)
            .unwrap_or(usize::MAX)
    });
    json(
        &list
            .into_iter()
            .map(|a| {
                let server = app.signs_in_with_server(a.id);
                let behalf =
                    nomailer_core::share::may_send_on_behalf(&app.store, a.id).unwrap_or(false);
                AccountDto::from(a)
                    .signs_in_with_server(server)
                    .sends_on_behalf(behalf)
            })
            .collect::<Vec<_>>(),
    )
}

/// Sets an account's colour, 1 to 8 (card ux-38, D50, slice 3), or gives it
/// the first free one when `colour` is 0; a local preference, never sent to
/// a server.
#[wasm_bindgen(js_name = setAccountColour)]
pub fn set_account_colour(account_id: f64, colour: u8) -> Answer {
    app()
        .store
        .set_account_colour(
            nomailer_core::model::AccountId(id(account_id)),
            (colour != 0).then_some(colour),
        )
        .map_err(|e| fail(store_error(&e)))?;
    json(&())
}

/// Shows or hides an account in the folder pane (card ux-42, slice 7, D88);
/// a local preference, never sent to a server.
#[wasm_bindgen(js_name = setAccountInPane)]
pub fn set_account_in_pane(account_id: f64, in_pane: bool) -> Answer {
    app()
        .store
        .set_account_in_pane(nomailer_core::model::AccountId(id(account_id)), in_pane)
        .map_err(|e| fail(store_error(&e)))?;
    json(&())
}

/// Records the order of the user's own accounts (card ux-38, D50); a local
/// preference, never sent to a server.
#[wasm_bindgen(js_name = setAccountOrder)]
pub fn set_account_order(account_ids: Vec<f64>) -> Answer {
    let order: Vec<_> = account_ids
        .into_iter()
        .map(|v| nomailer_core::model::AccountId(id(v)))
        .collect();
    app()
        .store
        .set_account_order(&order)
        .map_err(|e| fail(store_error(&e)))?;
    json(&())
}

#[wasm_bindgen(js_name = discoverServer)]
pub async fn discover_server(email: String) -> Answer {
    json(
        &app::discover_server(&app(), email.trim())
            .await
            .map_err(fail)?,
    )
}

#[wasm_bindgen(js_name = addAccount)]
pub async fn add_account(server: String, username: String, password: String) -> Answer {
    let app = app();
    let account = app::add_account(&app, &server, &username, &password)
        .await
        .map_err(fail)?;
    app::watch(&app, account.id);
    json(&AccountDto::from(account))
}

/// Adds an account that signed in with OAuth; `setTokenProvider` must have
/// been called.
#[wasm_bindgen(js_name = addAccountOauth)]
pub async fn add_account_oauth(server: String, username: String) -> Answer {
    let app = app();
    let account = app::add_account_oauth(&app, &server, &username)
        .await
        .map_err(fail)?;
    app::watch(&app, account.id);
    json(&AccountDto::from(account).signs_in_with_server(true))
}

/// Sets the function that returns a promise of a valid OAuth access token.
/// It is called with no argument, or with a token the server has just
/// refused so that the page renews it.
#[wasm_bindgen(js_name = setTokenProvider)]
pub fn set_token_provider(provider: Option<js_sys::Function>) {
    *app().token_provider.borrow_mut() = provider;
}

#[wasm_bindgen(js_name = removeAccount)]
pub async fn remove_account(account_id: f64) -> Answer {
    app::remove_account(&app(), AccountId(id(account_id)))
        .await
        .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = listMailboxes)]
pub fn list_mailboxes(account_id: f64) -> Answer {
    let list = app::mailbox_list(&app(), AccountId(id(account_id))).map_err(fail)?;
    json(&list)
}

/// The list order `sort` names (the desktop's `ListSortDto` as JSON; without
/// it, newest first) and the emails it holds (card ux-132).
fn list_sort(sort: Option<&str>) -> Result<(ListSort<'static>, Vec<EmailId>), JsValue> {
    Ok(match sort {
        Some(s) if !s.is_empty() => {
            let sort = parse::<dto::ListSortDto>(s)?;
            let held = sort.held();
            (sort.into(), held)
        }
        _ => (ListSort::default(), Vec::new()),
    })
}

/// `sort` is the desktop's `ListSortDto` as JSON; without it, newest first.
#[wasm_bindgen(js_name = listEmails)]
pub fn list_emails(mailbox_id: f64, offset: u32, limit: u32, sort: Option<String>) -> Answer {
    let (sort, held) = list_sort(sort.as_deref())?;
    let sort = ListSort {
        held: &held,
        ..sort
    };
    let list = app()
        .store
        .emails_in_mailbox(MailboxId(id(mailbox_id)), sort, offset, limit.min(500))
        .map_err(|e| fail(store_error(&e)))?;
    json(&dto::rows(list))
}

#[wasm_bindgen(js_name = listConversations)]
pub fn list_conversations(
    mailbox_id: f64,
    offset: u32,
    limit: u32,
    read: Option<String>,
    sort: Option<String>,
) -> Answer {
    // The list's sort object as JSON (card ux-19, D69), newest first without
    // one; `read` takes the place of its read filter when given.
    let (sort, held) = list_sort(sort.as_deref())?;
    let mut order = ListSort {
        held: &held,
        ..sort
    };
    if read.is_some() {
        order.read = dto::read_filter(read.as_deref());
    }
    let list = app()
        .store
        .conversations_sorted(MailboxId(id(mailbox_id)), order, offset, limit.min(500))
        .map_err(|e| fail(store_error(&e)))?;
    json(&dto::rows(list))
}

#[wasm_bindgen(js_name = listConversation)]
pub fn list_conversation(email_id: f64) -> Answer {
    let list = app()
        .store
        .conversation_of(EmailId(id(email_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(&dto::rows(list))
}

#[wasm_bindgen(js_name = syncAccount)]
pub async fn sync_account(account_id: f64) -> Answer {
    let app = app();
    let account = AccountId(id(account_id));
    let report = app::sync(&app, account).await.map_err(fail_with)?;
    // The sign-in works: push may run again if a refusal stopped it.
    app::enable_push(&app, account);
    json(&SyncReportDto::from(report))
}

#[wasm_bindgen(js_name = loadMessage)]
pub async fn load_message(
    email_id: f64,
    show_images: Option<bool>,
    text_links: Option<bool>,
) -> Answer {
    let show = show_images.unwrap_or(false);
    let (message, junk) = app::load_message(
        &app(),
        EmailId(id(email_id)),
        show,
        text_links.unwrap_or(false),
    )
    .await
    .map_err(fail)?;
    json(&MessageDto::shown(message, show, junk))
}

/// The Unsubscribe the reader confirmed (card ux-59), for `kind` `mail` or
/// `page` and the `domain` the confirmation named: a mail target is queued; a page answers `{"open": url}` for the
/// bridge to open in a new tab. One-click is never offered on the web.
#[wasm_bindgen]
pub fn unsubscribe(email_id: f64, kind: String, domain: String) -> Answer {
    use nomailer_core::unsubscribe::UnsubscribeAction;
    let app = app();
    let email = EmailId(id(email_id));
    let gone = || fail("This message no longer offers a way to unsubscribe.".into());
    if !app::may_unsubscribe(&app, email).map_err(|e| fail(store_error(&e)))? {
        return Err(gone());
    }
    let raw = app
        .store
        .raw_body(email)
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(gone)?;
    let action = nomailer_core::unsubscribe::of(&raw)
        .and_then(|u| u.action(false))
        .ok_or_else(gone)?;
    if action.kind() != kind || action.domain() != domain {
        return Err(fail(
            "The way to unsubscribe changed; open the message again.".into(),
        ));
    }
    match action {
        UnsubscribeAction::Mail(_) => {
            queued(queue::unsubscribe_by_mail(
                &app.store,
                &BrowserRandom,
                &BrowserClock,
                email,
            ))?;
            json(&serde_json::json!({}))
        }
        UnsubscribeAction::Page { url } => json(&serde_json::json!({ "open": url })),
        UnsubscribeAction::OneClick { .. } => Err(gone()),
    }
}

#[wasm_bindgen(js_name = listIdentities)]
pub fn list_identities(account_id: f64) -> Answer {
    let list = app()
        .store
        .identities(AccountId(id(account_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(&list.into_iter().map(IdentityDto::from).collect::<Vec<_>>())
}

/// One entry of the recipient autocomplete; the shape matches the desktop's.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SuggestionDto {
    kind: &'static str,
    name: Option<String>,
    email: String,
    detail: Option<String>,
    members: Vec<AddressDto>,
}

/// Stops suggesting a recent address until mail naming it arrives again
/// (card ux-95, D90); a local preference, never sent to a server.
#[wasm_bindgen(js_name = dismissSuggestion)]
pub fn dismiss_suggestion(account_id: f64, email: String) -> Answer {
    use nomailer_core::shell::Clock;
    app()
        .store
        .dismiss_suggestion(
            AccountId(id(account_id)),
            &email,
            BrowserClock.now_unix_millis() / 1000,
        )
        .map_err(|e| fail(store_error(&e)))?;
    json(&())
}

#[wasm_bindgen(js_name = suggestRecipients)]
pub fn suggest_recipients(account_id: f64, query: String) -> Answer {
    let app = app();
    let account = AccountId(id(account_id));
    let mut own: Vec<String> = app
        .store
        .identities(account)
        .map_err(|e| fail(store_error(&e)))?
        .into_iter()
        .map(|i| i.email.to_lowercase())
        .collect();
    if let Some(a) = app
        .store
        .account(account)
        .map_err(|e| fail(store_error(&e)))?
    {
        own.push(a.username.to_lowercase());
    }
    let list = nomailer_core::pim::suggest_recipients(&app.store, account, &query, &own, 8)
        .map_err(|e| fail(store_error(&e)))?;
    json(
        &list
            .into_iter()
            .map(|s| SuggestionDto {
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
                members: s.members.into_iter().map(AddressDto::from).collect(),
            })
            .collect::<Vec<_>>(),
    )
}

fn draft_dto(id: DraftId) -> Result<DraftDto, JsValue> {
    app()
        .store
        .draft(id)
        .map_err(|e| fail(store_error(&e)))?
        .map(DraftDto::from)
        .ok_or_else(|| fail("The draft no longer exists.".into()))
}

fn draft_attachments(draft: DraftId) -> Answer {
    let list = queue::attachments(&app().store, draft).map_err(|e| fail(queue_error(&e)))?;
    json(
        &list
            .into_iter()
            .map(DraftAttachmentDto::from)
            .collect::<Vec<_>>(),
    )
}

#[wasm_bindgen(js_name = createDraft)]
pub fn create_draft(account_id: f64) -> Answer {
    let app = app();
    let draft = queue::create_draft(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        AccountId(id(account_id)),
    )
    .map_err(|e| fail(queue_error(&e)))?;
    json(&draft_dto(draft)?)
}

/// A new message from the `mailto:` address of a clicked link (card ux-141).
#[wasm_bindgen(js_name = createAddressDraft)]
pub fn create_address_draft(
    address: String,
    email_id: Option<f64>,
    account_id: Option<f64>,
) -> Answer {
    let app = app();
    let place = match (email_id, account_id) {
        (Some(email), _) => queue::AddressIn::Email(EmailId(id(email))),
        (None, Some(account)) => queue::AddressIn::File(AccountId(id(account))),
        (None, None) => return Err(fail("There is no account to write from.".into())),
    };
    let draft =
        queue::create_address_draft(&app.store, &BrowserRandom, &BrowserClock, place, &address)
            .map_err(|e| fail(queue_error(&e)))?;
    json(&draft_dto(draft)?)
}

#[wasm_bindgen(js_name = createReply)]
pub async fn create_reply(email_id: f64, mode: String) -> Answer {
    let mode = match mode.as_str() {
        "reply" => ReplyMode::Reply,
        "replyAll" => ReplyMode::ReplyAll,
        "forward" => ReplyMode::Forward,
        "forwardAttachment" => ReplyMode::ForwardAttachment,
        _ => return Err(fail("Unknown reply mode.".into())),
    };
    let made = app::create_reply(&app(), EmailId(id(email_id)), mode)
        .await
        .map_err(fail)?;
    let mut dto = draft_dto(made.draft)?;
    dto.notice = made.notice;
    json(&dto)
}

#[wasm_bindgen(js_name = loadDraft)]
pub fn load_draft(draft_id: f64) -> Answer {
    json(&draft_dto(DraftId(id(draft_id)))?)
}

#[wasm_bindgen(js_name = saveDraft)]
pub fn save_draft(draft_id: f64, fields: String) -> Answer {
    let fields = DraftFieldsDto::parse(&fields).map_err(fail)?;
    let save = if fields.drop_quote {
        queue::save_draft_dropping_quote
    } else {
        queue::save_draft
    };
    let content = fields.content().map_err(fail)?;
    let app = app();
    queued(save(
        &app.store,
        &BrowserClock,
        DraftId(id(draft_id)),
        content,
    ))
}

/// Moves a draft to the account of the identity the user chose (card
/// ux-10) and returns it with its new id.
#[wasm_bindgen(js_name = moveDraft)]
pub fn move_draft(draft_id: f64, account_id: f64, fields: String) -> Answer {
    let fields = DraftFieldsDto::parse(&fields).map_err(fail)?;
    let app = app();
    // "Edit original" moved the quote into the body (card ux-91, D89).
    if fields.drop_quote {
        nomailer_core::shell::Store::drop_draft_quote(&app.store, DraftId(id(draft_id)))
            .map_err(|e| fail(e.to_string()))?;
    }
    let content = fields.content().map_err(fail)?;
    let moved = queue::move_draft(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        DraftId(id(draft_id)),
        AccountId(id(account_id)),
        content,
    )
    .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&draft_dto(moved)?)
}

#[wasm_bindgen(js_name = sendDraft)]
pub fn send_draft(draft_id: f64, fields: String, send_at: Option<f64>) -> Answer {
    let fields = DraftFieldsDto::parse(&fields).map_err(fail)?;
    let app = app();
    // "Edit original" moved the quote into the body (card ux-91, D89).
    if fields.drop_quote {
        nomailer_core::shell::Store::drop_draft_quote(&app.store, DraftId(id(draft_id)))
            .map_err(|e| fail(e.to_string()))?;
    }
    let content = fields.content().map_err(fail)?;
    #[allow(clippy::cast_possible_truncation)]
    let send_at = send_at.map(|t| t as i64);
    queued(queue::send_draft_at(
        &app.store,
        &BrowserClock,
        DraftId(id(draft_id)),
        content,
        send_at,
    ))
}

/// Takes back a send that has not happened yet: `"editable"` when the draft
/// can be edited now, `"queued"` when the server holds the message and its
/// cancellation is queued (card p4-13).
#[wasm_bindgen(js_name = unscheduleDraft)]
pub fn unschedule_draft(draft_id: f64) -> Answer {
    let app = app();
    let result = queue::unschedule(&app.store, &BrowserClock, DraftId(id(draft_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&match result {
        queue::Unscheduled::Editable => "editable",
        queue::Unscheduled::Queued => "queued",
    })
}

/// The longest delay, in seconds, the account's server holds a message for
/// sending later, as the last sync found.
#[wasm_bindgen(js_name = delayedSendLimit)]
pub fn delayed_send_limit(account_id: f64) -> Answer {
    json(&app().delayed_send.borrow().get(&id(account_id)).copied())
}

/// The mailbox quota last read from the account's server (card p4-15).
#[wasm_bindgen(js_name = accountQuota)]
pub fn account_quota(account_id: f64) -> Answer {
    let quota = app()
        .store
        .quota(AccountId(id(account_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(&dto::QuotaStateDto::from_status(quota))
}

#[wasm_bindgen(js_name = discardDraft)]
pub fn discard_draft(draft_id: f64) -> Answer {
    let app = app();
    queued(queue::discard_draft(
        &app.store,
        &BrowserClock,
        DraftId(id(draft_id)),
    ))
}

#[wasm_bindgen(js_name = reopenDraft)]
pub fn reopen_draft(draft_id: f64) -> Answer {
    queue::reopen_draft(&app().store, DraftId(id(draft_id))).map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

#[wasm_bindgen(js_name = retryDraft)]
pub fn retry_draft(draft_id: f64) -> Answer {
    let app = app();
    queued(queue::retry(
        &app.store,
        &BrowserClock,
        DraftId(id(draft_id)),
    ))
}

#[wasm_bindgen(js_name = draftForEmail)]
pub fn draft_for_email(email_id: f64) -> Answer {
    let draft = app()
        .store
        .draft_for_email(EmailId(id(email_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(&draft.map(|d| d.0))
}

#[wasm_bindgen(js_name = listOutbox)]
pub fn list_outbox(account_id: f64) -> Answer {
    let list = queue::outbox(&app().store, &BrowserClock, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&list.into_iter().map(OutboxDto::from).collect::<Vec<_>>())
}

#[wasm_bindgen(js_name = listDraftAttachments)]
pub fn list_draft_attachments(draft_id: f64) -> Answer {
    draft_attachments(DraftId(id(draft_id)))
}

/// The bytes of one file attached to a draft, for the composer's preview and
/// for placing a picture in the body (card ux-96).
#[wasm_bindgen(js_name = draftAttachmentData)]
pub fn draft_attachment_data(
    draft_id: f64,
    attachment_id: f64,
) -> Result<js_sys::Uint8Array, JsValue> {
    let app = app();
    let listed =
        queue::attachments(&app.store, DraftId(id(draft_id))).map_err(|e| fail(queue_error(&e)))?;
    let wanted = id(attachment_id);
    let gone = || fail("The attachment no longer exists.".into());
    if !listed.iter().any(|a| a.id.0 == wanted) {
        return Err(gone());
    }
    let data = app
        .store
        .draft_attachment_data(AttachmentId(wanted))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(gone)?;
    Ok(js_sys::Uint8Array::from(data.as_slice()))
}

/// Attaches one file the page read from a file picker.
#[wasm_bindgen(js_name = addAttachment)]
pub fn add_attachment(draft_id: f64, name: String, data: Vec<u8>) -> Answer {
    let draft = DraftId(id(draft_id));
    let app = app();
    let limit = attachment_limit_of(&app, draft);
    queue::add_attachment_within(&app.store, &BrowserClock, draft, &name, &data, limit)
        .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    draft_attachments(draft)
}

/// How many more bytes of attachments the draft takes.
#[wasm_bindgen(js_name = attachmentRoom)]
pub fn attachment_room(draft_id: f64) -> Result<f64, JsValue> {
    let used: usize = queue::attachments(&app().store, DraftId(id(draft_id)))
        .map_err(|e| fail(queue_error(&e)))?
        .iter()
        .map(|a| a.size)
        .sum();
    let limit = attachment_limit_of(&app(), DraftId(id(draft_id)));
    #[allow(clippy::cast_precision_loss)]
    Ok(limit.saturating_sub(used) as f64)
}

/// The most attachment bytes a draft's account allows: what its server stated
/// at the last sync, else the core's default.
fn attachment_limit_of(app: &app::App, draft: DraftId) -> usize {
    let stated = app
        .store
        .draft(draft)
        .ok()
        .flatten()
        .and_then(|d| app.attachment_limit.borrow().get(&d.account.0).copied());
    stated
        .and_then(|l| usize::try_from(l).ok())
        .unwrap_or(queue::MAX_ATTACHMENT_BYTES)
}

#[wasm_bindgen(js_name = removeAttachment)]
pub fn remove_attachment(draft_id: f64, attachment_id: f64) -> Answer {
    let draft = DraftId(id(draft_id));
    let app = app();
    queue::remove_attachment(
        &app.store,
        &BrowserClock,
        draft,
        AttachmentId(id(attachment_id)),
    )
    .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    draft_attachments(draft)
}

#[wasm_bindgen(js_name = getSignatureState)]
pub fn get_signature_state(account_id: f64) -> Answer {
    let view = queue::signatures(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&SignatureStateDto::from(view))
}

#[wasm_bindgen(js_name = setSignature)]
pub fn set_signature(
    account_id: f64,
    identity_id: f64,
    html: String,
    reply: Option<String>,
) -> Answer {
    let reply = match reply {
        Some(r) => Some(
            parse::<dto::ReplySignatureDto>(&r)?
                .into_core()
                .map_err(fail)?,
        ),
        None => None,
    };
    let app = app();
    queued(queue::save_signature(
        &app.store,
        &BrowserClock,
        AccountId(id(account_id)),
        IdentityId(id(identity_id)),
        &html,
        reply.as_ref(),
    ))
}

#[wasm_bindgen(js_name = dismissSignatureFailure)]
pub fn dismiss_signature_failure(account_id: f64) -> Answer {
    queue::dismiss_signature_failure(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

#[wasm_bindgen(js_name = setRead)]
pub fn set_read(email_id: f64, read: bool) -> Answer {
    let app = app();
    queued(queue::set_keyword(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
        Keyword::SEEN,
        read,
    ))
}

#[wasm_bindgen(js_name = setFlagged)]
pub fn set_flagged(email_id: f64, flagged: bool) -> Answer {
    let app = app();
    queued(queue::set_keyword(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
        Keyword::FLAGGED,
        flagged,
    ))
}

// ---- receipts, categories and follow-up flags (cards p4-14, p4-23) ----------

/// What the reading pane does about a message's read-receipt request under
/// the user's policy: `none`, `ask`, `sent` or `ignored`; as the desktop's
/// `receipt_state`.
#[wasm_bindgen(js_name = receiptState)]
pub fn receipt_state(email_id: f64, policy: String, outside_domain: bool) -> Answer {
    use nomailer_core::receipts::{self, Decision, ReceiptPolicy};
    let policy = match policy.as_str() {
        "ask" => ReceiptPolicy::Ask,
        "never" => ReceiptPolicy::Never,
        "always" => ReceiptPolicy::Always { outside_domain },
        other => return Err(fail(format!("unknown read receipt policy {other:?}"))),
    };
    let app = app();
    let email = EmailId(id(email_id));
    let none = || json(&serde_json::json!({ "state": "none", "to": [], "elsewhere": false }));
    let Some(raw) = app
        .store
        .raw_body(email)
        .map_err(|e| fail(store_error(&e)))?
    else {
        return none();
    };
    let Some(item) = app.store.email(email).map_err(|e| fail(store_error(&e)))? else {
        return none();
    };
    let Some(mut request) = receipts::request_of(&raw, &item.keywords) else {
        return none();
    };
    let Some(locator) = app
        .store
        .email_locator(email)
        .map_err(|e| fail(store_error(&e)))?
    else {
        return none();
    };
    // Mail in Junk or Deleted Items is never answered without asking.
    let held = app
        .store
        .email_mailboxes(email)
        .map_err(|e| fail(store_error(&e)))?;
    let mailboxes = app
        .store
        .mailboxes(locator.account)
        .map_err(|e| fail(store_error(&e)))?;
    request.unsolicited |= receipts::in_junk_or_trash(&held, &mailboxes);
    let mut own: Vec<String> = app
        .store
        .identities(locator.account)
        .map_err(|e| fail(store_error(&e)))?
        .into_iter()
        .map(|i| i.email)
        .collect();
    if let Some(a) = app
        .store
        .account(locator.account)
        .map_err(|e| fail(store_error(&e)))?
    {
        own.push(a.username);
    }
    let (send, answer) = match receipts::decide(policy, &request, &own) {
        Decision::Ask => {
            return json(&serde_json::json!({
                "state": "ask",
                "to": request.notify_addresses(),
                "elsewhere": request.goes_elsewhere(),
            }));
        }
        Decision::Send => (true, "sent"),
        Decision::Ignore => (false, "ignored"),
    };
    queued(queue::answer_receipt(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        email,
        send,
        true,
    ))?;
    json(&serde_json::json!({ "state": answer, "to": [], "elsewhere": false }))
}

/// The read-receipt bar's Send receipt (`send`) or Don't send.
#[wasm_bindgen(js_name = answerReceipt)]
pub fn answer_receipt(email_id: f64, send: bool) -> Answer {
    let app = app();
    queued(queue::answer_receipt(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        EmailId(id(email_id)),
        send,
        false,
    ))
}

/// The summary of a received delivery or read report, or `null`.
#[wasm_bindgen(js_name = reportSummary)]
pub fn report_summary(email_id: f64) -> Answer {
    let raw = app()
        .store
        .raw_body(EmailId(id(email_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(
        &raw.as_deref()
            .and_then(nomailer_core::receipts::report_summary)
            .map(dto::ReportSummaryDto::from),
    )
}

/// Whether the account's server returns delivery receipts, as the last
/// sync found.
#[wasm_bindgen(js_name = deliveryReceipts)]
pub fn delivery_receipts(account_id: f64) -> Answer {
    json(&app().delivery_receipts.borrow().contains(&id(account_id)))
}

/// Adds the category `name` to an email (`on`) or removes it.
#[wasm_bindgen(js_name = setCategory)]
pub fn set_category(email_id: f64, name: String, on: bool) -> Answer {
    let keyword = nomailer_core::category::keyword_for(&name).map_err(|e| fail(e.to_string()))?;
    let app = app();
    queued(queue::set_keyword(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
        keyword.as_str(),
        on,
    ))
}

/// Sets the follow-up of an email; `target` and `context` are JSON as the
/// desktop's `set_follow_up` takes them.
#[wasm_bindgen(js_name = setFollowUp)]
pub fn set_follow_up(email_id: f64, target: String, context: String) -> Answer {
    let target = parse::<dto::FollowUpTargetDto>(&target)?;
    let context = parse::<dto::DateContextDto>(&context)?;
    let app = app();
    queued(queue::set_follow_up(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
        &target.into(),
        &context.into(),
    ))
}

#[wasm_bindgen(js_name = moveEmail)]
pub fn move_email(email_id: f64, from_mailbox_id: Option<f64>, to_mailbox_id: f64) -> Answer {
    let app = app();
    queued(queue::move_email(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
        from_mailbox_id.map(|m| MailboxId(id(m))),
        MailboxId(id(to_mailbox_id)),
    ))
}

#[wasm_bindgen(js_name = deleteEmail)]
pub fn delete_email(email_id: f64) -> Answer {
    let app = app();
    queued(queue::delete_email(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
    ))
}

#[wasm_bindgen(js_name = moveConversation)]
pub fn move_conversation(email_id: f64, from_mailbox_id: f64, to_mailbox_id: f64) -> Answer {
    let app = app();
    queued(
        queue::move_conversation(
            &app.store,
            &BrowserClock,
            EmailId(id(email_id)),
            MailboxId(id(from_mailbox_id)),
            MailboxId(id(to_mailbox_id)),
        )
        .map(drop),
    )
}

#[wasm_bindgen(js_name = deleteConversation)]
pub fn delete_conversation(email_id: f64, mailbox_id: f64) -> Answer {
    let app = app();
    queued(
        queue::delete_conversation(
            &app.store,
            &BrowserClock,
            EmailId(id(email_id)),
            MailboxId(id(mailbox_id)),
        )
        .map(drop),
    )
}

#[wasm_bindgen(js_name = setConversationFlagged)]
pub fn set_conversation_flagged(email_id: f64, mailbox_id: f64, flagged: bool) -> Answer {
    let app = app();
    queued(
        queue::set_conversation_keyword(
            &app.store,
            &BrowserClock,
            EmailId(id(email_id)),
            MailboxId(id(mailbox_id)),
            Keyword::FLAGGED,
            flagged,
        )
        .map(drop),
    )
}

#[wasm_bindgen(js_name = destroyEmail)]
pub fn destroy_email(email_id: f64) -> Answer {
    let app = app();
    queued(queue::destroy_email(
        &app.store,
        &BrowserClock,
        EmailId(id(email_id)),
    ))
}

#[wasm_bindgen(js_name = listFailedChanges)]
pub fn list_failed_changes(account_id: f64) -> Answer {
    let list = queue::failed_changes(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(
        &list
            .into_iter()
            .map(FailedChangeDto::from)
            .collect::<Vec<_>>(),
    )
}

/// Makes a refused email change again (card ux-05).
#[wasm_bindgen(js_name = retryChange)]
pub fn retry_change(account_id: f64, operation_id: f64) -> Answer {
    queued(queue::retry_change(
        &app().store,
        &BrowserClock,
        AccountId(id(account_id)),
        OperationId(id(operation_id)),
    ))
}

/// Replaces the password of an account once the server accepts it (card
/// ux-05).
#[wasm_bindgen(js_name = updatePassword)]
pub async fn update_password(account_id: f64, password: String) -> Answer {
    let app = app();
    let account = AccountId(id(account_id));
    app::update_password(&app, account, &password)
        .await
        .map_err(fail_with)?;
    app::enable_push(&app, account);
    json(&())
}

#[wasm_bindgen(js_name = dismissChange)]
pub fn dismiss_change(account_id: f64, operation_id: f64) -> Answer {
    queue::dismiss_change(
        &app().store,
        AccountId(id(account_id)),
        OperationId(id(operation_id)),
    )
    .map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

/// Stored messages that pass the filters (the in-memory store indexes no
/// text, so text alone finds nothing here; the server search covers it).
#[wasm_bindgen(js_name = searchLocal)]
pub fn search_local(account_id: f64, text: String, filters: Option<String>) -> Answer {
    let filters = match filters.as_deref() {
        Some(f) if !f.is_empty() => parse::<dto::SearchFiltersDto>(f)?.into(),
        _ => SearchFilters::default(),
    };
    let list =
        nomailer_core::search::local(&app().store, AccountId(id(account_id)), &text, &filters)
            .map_err(|e| fail(store_error(&e)))?;
    json(&dto::rows(list))
}

#[wasm_bindgen(js_name = searchServer)]
pub async fn search_server(account_id: f64, text: String, filters: Option<String>) -> Answer {
    let filters = match filters.as_deref() {
        Some(f) if !f.is_empty() => parse::<dto::SearchFiltersDto>(f)?.into(),
        _ => SearchFilters::default(),
    };
    let list = app::search_server(&app(), AccountId(id(account_id)), &text, &filters)
        .await
        .map_err(fail)?;
    json(&dto::rows(list))
}

/// Creates a folder: it exists locally at once and on the server through the
/// queue.
// ---- automatic replies, rules and the problem report (card p4-08) -------------

#[wasm_bindgen(js_name = getAutoReplies)]
pub fn get_auto_replies(account_id: f64) -> Answer {
    json(&settings::auto_replies(&app(), AccountId(id(account_id))).map_err(fail)?)
}

#[wasm_bindgen(js_name = setAutoReplies)]
pub fn set_auto_replies(account_id: f64, fields: String) -> Answer {
    queued(settings::save_auto_replies(
        &app(),
        AccountId(id(account_id)),
        parse(&fields)?,
    ))
}

#[wasm_bindgen(js_name = dismissAutoRepliesFailure)]
pub fn dismiss_auto_replies_failure(account_id: f64) -> Answer {
    queue::dismiss_auto_replies_failure(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

#[wasm_bindgen(js_name = getRules)]
pub fn get_rules(account_id: f64) -> Answer {
    json(&settings::rules(&app(), AccountId(id(account_id))).map_err(fail)?)
}

#[wasm_bindgen(js_name = setRules)]
pub fn set_rules(
    account_id: f64,
    base: String,
    expected: Option<String>,
    edit: String,
    replace_reserved: bool,
) -> Answer {
    let app = app();
    let answer = settings::save_rules(
        &app,
        AccountId(id(account_id)),
        &base,
        expected.as_deref(),
        &parse::<serde_json::Value>(&edit)?,
        replace_reserved,
    )
    .map_err(fail)?;
    app::run_queue(&app);
    json(&answer)
}

#[wasm_bindgen(js_name = dismissRulesFailure)]
pub fn dismiss_rules_failure(account_id: f64) -> Answer {
    queue::dismiss_rules_failure(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

/// How many stored messages of a folder a rule matches; reads the store only.
#[wasm_bindgen(js_name = countRuleMatches)]
pub fn count_rule_matches(mailbox_id: f64, rule: String) -> Answer {
    json(
        &settings::count_rule_matches(&app(), MailboxId(id(mailbox_id)), parse(&rule)?)
            .map_err(fail)?,
    )
}

/// Runs a rule on the stored messages of a folder through the queue.
#[wasm_bindgen(js_name = runRuleNow)]
pub fn run_rule_now(mailbox_id: f64, rule: String) -> Answer {
    let app = app();
    let run =
        settings::run_rule_now(&app, MailboxId(id(mailbox_id)), parse(&rule)?).map_err(fail)?;
    app::run_queue(&app);
    json(&run)
}

/// The problem report as it would be saved (a JSON string).
#[wasm_bindgen(js_name = previewProblemReport)]
pub fn preview_problem_report() -> Answer {
    json(&settings::problem_report(&app()).map_err(fail)?)
}

/// One line about an uncaught error of the page, for the problem report
/// (card p2-41); the log redacts and cuts it.
#[wasm_bindgen(js_name = logUiError)]
pub fn log_ui_error(line: String) -> Answer {
    let line: String = line.chars().take(2_000).collect();
    app().log.log(Level::Error, "ui", &line);
    json(&())
}

/// The text the user saw, redacted once more, for the page to save (a JSON
/// string).
#[wasm_bindgen(js_name = finalProblemReport)]
pub fn final_problem_report(
    text: String,
    about: Option<String>,
    description: Option<String>,
) -> Answer {
    let about: Option<settings::ProblemChoice> = about.as_deref().map(parse).transpose()?;
    json(
        &settings::final_report(&app(), &text, about.as_ref(), description.as_deref())
            .map_err(fail)?,
    )
}

/// Report a problem (card ux-127, D104): queues the message to the support
/// contact; `message` is a JSON object. Returns the draft id.
#[wasm_bindgen(js_name = sendProblemReport)]
pub fn send_problem_report(message: String) -> Answer {
    let message: settings::ProblemReportMessage = parse(&message)?;
    let app = app();
    let limit = app
        .attachment_limit
        .borrow()
        .get(&message.account_id())
        .copied()
        .and_then(|l| usize::try_from(l).ok())
        .unwrap_or(queue::MAX_ATTACHMENT_BYTES);
    let draft = settings::send_report(&app, message, limit).map_err(fail)?;
    app::run_queue(&app);
    json(&draft)
}

// ---- folder and list housekeeping (card p4-19) ---------------------------------

#[wasm_bindgen(js_name = renameMailbox)]
pub fn rename_mailbox(mailbox_id: f64, name: String) -> Answer {
    queued(housekeeping::rename_mailbox(
        &app().store,
        &BrowserClock,
        MailboxId(id(mailbox_id)),
        &name,
    ))
}

#[wasm_bindgen(js_name = moveMailbox)]
pub fn move_mailbox(mailbox_id: f64, parent_id: Option<f64>) -> Answer {
    queued(housekeeping::move_mailbox(
        &app().store,
        &BrowserClock,
        MailboxId(id(mailbox_id)),
        parent_id.map(|p| MailboxId(id(p))),
    ))
}

fn deletion_name(d: housekeeping::FolderDeletion) -> &'static str {
    match d {
        housekeeping::FolderDeletion::ToDeletedItems => "deletedItems",
        housekeeping::FolderDeletion::Permanently => "permanently",
    }
}

/// What deleting the folder would do: `deletedItems` or `permanently`.
#[wasm_bindgen(js_name = folderDeletion)]
pub fn folder_deletion(mailbox_id: f64) -> Answer {
    let d = housekeeping::deletion(&app().store, MailboxId(id(mailbox_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&deletion_name(d))
}

#[wasm_bindgen(js_name = deleteMailbox)]
pub fn delete_mailbox(mailbox_id: f64) -> Answer {
    let app = app();
    let d = housekeeping::delete_mailbox(&app.store, &BrowserClock, MailboxId(id(mailbox_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&deletion_name(d))
}

#[wasm_bindgen(js_name = markMailboxRead)]
pub fn mark_mailbox_read(mailbox_id: f64) -> Answer {
    queued(housekeeping::mark_mailbox_read(
        &app().store,
        &BrowserClock,
        MailboxId(id(mailbox_id)),
    ))
}

#[wasm_bindgen(js_name = emptyMailbox)]
pub fn empty_mailbox(mailbox_id: f64) -> Answer {
    queued(housekeeping::empty_mailbox(
        &app().store,
        &BrowserClock,
        MailboxId(id(mailbox_id)),
    ))
}

#[wasm_bindgen(js_name = markJunk)]
pub fn mark_junk(email_id: f64, from_mailbox_id: Option<f64>, junk: bool) -> Answer {
    queued(housekeeping::mark_junk(
        &app().store,
        &BrowserClock,
        EmailId(id(email_id)),
        from_mailbox_id.map(|m| MailboxId(id(m))),
        junk,
    ))
}

#[wasm_bindgen(js_name = blockSender)]
pub fn block_sender(account_id: f64, address: String) -> Answer {
    queued(housekeeping::block_sender(
        &app().store,
        &BrowserClock,
        AccountId(id(account_id)),
        &address,
    ))
}

#[wasm_bindgen(js_name = unblockSender)]
pub fn unblock_sender(account_id: f64, address: String) -> Answer {
    queued(housekeeping::unblock_sender(
        &app().store,
        &BrowserClock,
        AccountId(id(account_id)),
        &address,
    ))
}

/// Mutes or unmutes the conversation of an email (card p4-22, D46).
#[wasm_bindgen(js_name = muteConversation)]
pub fn mute_conversation(email_id: f64, muted: bool) -> Answer {
    let app = app();
    queued(
        nomailer_core::mute::set(&app.store, &BrowserClock, EmailId(id(email_id)), muted).map(drop),
    )
}

/// Snoozes an email until `until` (seconds since the Unix epoch) from the
/// folder `mailbox_id` (card ux-56, D61); with `conversation`, every message
/// of its conversation in that folder.
#[wasm_bindgen(js_name = snoozeEmail)]
pub fn snooze_email(
    email_id: f64,
    mailbox_id: Option<f64>,
    until: f64,
    conversation: bool,
) -> Answer {
    let app = app();
    let email = EmailId(id(email_id));
    #[allow(clippy::cast_possible_truncation)]
    let until = until as i64;
    queued(match (conversation, mailbox_id) {
        (true, Some(m)) => nomailer_core::snooze::snooze_conversation(
            &app.store,
            &BrowserClock,
            email,
            MailboxId(id(m)),
            until,
        )
        .map(drop),
        _ => nomailer_core::snooze::snooze(
            &app.store,
            &BrowserClock,
            email,
            mailbox_id.map(|m| MailboxId(id(m))),
            until,
        ),
    })
}

/// Brings a snoozed email back to the Inbox now (card ux-56).
#[wasm_bindgen(js_name = unsnoozeEmail)]
pub fn unsnooze_email(email_id: f64) -> Answer {
    let app = app();
    queued(
        nomailer_core::snooze::unsnooze(&app.store, &BrowserClock, EmailId(id(email_id))).map(drop),
    )
}

/// Wakes the stored snoozed messages whose time has come (card ux-56);
/// answers how many came back. The page calls it on a timer.
#[wasm_bindgen(js_name = wakeSnoozed)]
pub fn wake_snoozed() -> Answer {
    let app = app();
    let woken = nomailer_core::snooze::wake(
        &app.store,
        &BrowserClock,
        None,
        nomailer_core::shell::Clock::now_unix_millis(&BrowserClock),
    )
    .map_err(|e| fail(queue_error(&e)))?;
    if !woken.is_empty() {
        app::run_queue(&app);
    }
    json(&woken.len())
}

/// Pins or unpins an email (card ux-56, D61); with `conversation` and a
/// folder, the conversation in that folder.
#[wasm_bindgen(js_name = pinEmail)]
pub fn pin_email(
    email_id: f64,
    mailbox_id: Option<f64>,
    pinned: bool,
    conversation: bool,
) -> Answer {
    let app = app();
    let email = EmailId(id(email_id));
    queued(match (conversation, mailbox_id) {
        (true, Some(m)) => nomailer_core::pin::set_conversation(
            &app.store,
            &BrowserClock,
            email,
            MailboxId(id(m)),
            pinned,
        )
        .map(drop),
        _ => nomailer_core::pin::set(&app.store, &BrowserClock, email, pinned).map(drop),
    })
}

/// The photos of stored cards for these addresses (JSON array of strings),
/// keyed by lower-case address (card p4-22).
#[wasm_bindgen(js_name = contactPhotos)]
pub fn contact_photos(addresses: String) -> Answer {
    let list: Vec<String> = parse(&addresses)?;
    json(&pim::contacts::contact_photos(&app(), &list).map_err(fail)?)
}

/// The bytes of an event attachment, for the preview and for saving
/// (card p4-22).
#[wasm_bindgen(js_name = eventAttachmentData)]
pub async fn event_attachment_data(
    event_id: f64,
    key: String,
) -> Result<js_sys::Uint8Array, JsValue> {
    let data = pim::calendar::attachment_data(&app(), id(event_id), &key)
        .await
        .map_err(fail)?;
    Ok(js_sys::Uint8Array::from(data.as_slice()))
}

#[wasm_bindgen(js_name = createMailbox)]
pub fn create_mailbox(account_id: f64, name: String, parent_id: Option<f64>) -> Answer {
    json(&app::create_mailbox(&app(), id(account_id), &name, parent_id.map(id)).map_err(fail)?)
}

/// The decoded content of an attachment of a stored message, for the page
/// to hand to the browser as a download: `{ name, contentType, data }`.
#[wasm_bindgen(js_name = fetchAttachment)]
pub async fn fetch_attachment(email_id: f64, index: u32) -> Result<JsValue, JsValue> {
    let raw = app::raw(&app(), EmailId(id(email_id)))
        .await
        .map_err(fail)?;
    let (info, bytes) = nomailer_core::attachment::extract(&raw, index as usize)
        .ok_or_else(|| fail("The attachment no longer exists.".into()))?;
    let out = js_sys::Object::new();
    let set =
        |key: &str, value: JsValue| js_sys::Reflect::set(&out, &JsValue::from_str(key), &value);
    let _ = set("name", JsValue::from_str(&info.name));
    let _ = set("contentType", JsValue::from_str(&info.content_type));
    let _ = set("data", js_sys::Uint8Array::from(bytes.as_slice()).into());
    Ok(out.into())
}

#[wasm_bindgen(js_name = loadOlder)]
pub async fn load_older(mailbox_id: f64) -> Answer {
    let (stored, complete) = app::older(&app(), MailboxId(id(mailbox_id)))
        .await
        .map_err(fail)?;
    json(&OlderDto { stored, complete })
}

/// Sets the function called with an account id after the queue synced the
/// account by itself; `null` removes it.
#[wasm_bindgen(js_name = setMailChangedHandler)]
pub fn set_mail_changed_handler(handler: Option<js_sys::Function>) {
    *app().on_changed.borrow_mut() = handler;
}

/// Sets the function called with `{accountId, error}` as JSON text after a
/// sync that push or its fallback started failed, or succeeded again after
/// a failure (`error` is null then); `null` removes it.
#[wasm_bindgen(js_name = setSyncErrorHandler)]
pub fn set_sync_error_handler(handler: Option<js_sys::Function>) {
    *app().on_sync_error.borrow_mut() = handler;
}

/// Tells push whether the page is visible: while it is hidden, changes are
/// synced at most once a minute; becoming visible syncs a held change.
#[wasm_bindgen(js_name = setPageVisible)]
pub fn set_page_visible(visible: bool) {
    app().push.set_visible(visible);
}

// ---- calendar and contacts ---------------------------------------------------------

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, JsValue> {
    serde_json::from_str(text).map_err(|_| fail("NoMailer could not read the form.".into()))
}

fn opt(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// Calendars the account has, by sort order and name.
#[wasm_bindgen(js_name = listCalendars)]
pub fn list_calendars(account_id: f64) -> Answer {
    json(&pim::calendar::list_calendars(&app(), id(account_id)).map_err(fail)?)
}

#[wasm_bindgen(js_name = setCalendarColor)]
pub fn set_calendar_color(calendar_id: f64, color: String) -> Answer {
    pim::calendar::set_calendar_color(&app(), id(calendar_id), color).map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = listOccurrences)]
pub fn list_occurrences(account_id: f64, from: f64, until: f64, zone: String) -> Answer {
    json(
        &pim::calendar::list_occurrences(&app(), id(account_id), id(from), id(until), zone)
            .map_err(fail)?,
    )
}

#[wasm_bindgen(js_name = loadEvent)]
pub fn load_event(event_id: f64, recurrence_id: Option<String>) -> Answer {
    json(&pim::calendar::load_event(&app(), id(event_id), opt(recurrence_id)).map_err(fail)?)
}

#[wasm_bindgen(js_name = createEvent)]
pub fn create_event(
    account_id: f64,
    calendar_id: f64,
    fields: String,
    notify: Option<bool>,
) -> Answer {
    json(
        &pim::calendar::create_event(
            &app(),
            id(account_id),
            id(calendar_id),
            parse(&fields)?,
            notify,
        )
        .map_err(fail)?,
    )
}

#[wasm_bindgen(js_name = updateEvent)]
pub fn update_event(
    event_id: f64,
    recurrence_id: Option<String>,
    scope: String,
    fields: String,
    calendar_id: Option<f64>,
    notify: Option<bool>,
) -> Answer {
    pim::calendar::update_event(
        &app(),
        id(event_id),
        opt(recurrence_id),
        parse(&format!("\"{scope}\""))?,
        parse(&fields)?,
        calendar_id.map(id),
        notify,
    )
    .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = moveEvent)]
pub fn move_event(
    event_id: f64,
    recurrence_id: Option<String>,
    delta_seconds: f64,
    notify: Option<bool>,
) -> Answer {
    pim::calendar::move_event(
        &app(),
        id(event_id),
        opt(recurrence_id),
        id(delta_seconds),
        notify,
    )
    .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = deleteEvent)]
pub fn delete_event(
    event_id: f64,
    recurrence_id: Option<String>,
    scope: String,
    notify: Option<bool>,
) -> Answer {
    pim::calendar::delete_event(
        &app(),
        id(event_id),
        opt(recurrence_id),
        parse(&format!("\"{scope}\""))?,
        notify,
    )
    .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = loadInvitation)]
pub fn load_invitation(email_id: f64, zone: String) -> Answer {
    json(&pim::calendar::load_invitation(&app(), id(email_id), zone).map_err(fail)?)
}

#[wasm_bindgen(js_name = respondInvitation)]
pub fn respond_invitation(email_id: f64, response: String) -> Answer {
    json(&pim::calendar::respond_invitation(&app(), id(email_id), response).map_err(fail)?)
}

/// Calendar and contacts changes the server refused (card ux-87).
#[wasm_bindgen(js_name = listRefusedPimChanges)]
pub fn list_refused_pim_changes(account_id: f64) -> Answer {
    json(&pim::calendar::refused_changes(&app(), AccountId(id(account_id))).map_err(fail)?)
}

#[wasm_bindgen(js_name = dismissRefusedPimChange)]
pub fn dismiss_refused_pim_change(account_id: f64, refused_id: f64) -> Answer {
    pim::calendar::dismiss_refused_change(&app(), AccountId(id(account_id)), id(refused_id))
        .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = proposeTime)]
pub fn propose_time(email_id: f64, start: f64, end: f64) -> Answer {
    pim::calendar::propose_time(&app(), id(email_id), id(start), id(end)).map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = lookupAvailability)]
pub async fn lookup_availability(
    account_id: f64,
    addresses: String,
    from: f64,
    until: f64,
    zone: String,
    exclude_event_id: Option<f64>,
) -> Answer {
    json(
        &pim::calendar::lookup_availability(
            &app(),
            id(account_id),
            parse(&addresses)?,
            id(from),
            id(until),
            zone,
            exclude_event_id.map(id),
        )
        .await
        .map_err(fail)?,
    )
}

/// The alerts that are due now, for the page's own reminders panel.
#[wasm_bindgen(js_name = listReminders)]
pub fn list_reminders(zone: String) -> Answer {
    json(&pim::reminders::list_reminders(&app(), &BrowserClock, &zone).map_err(fail)?)
}

#[wasm_bindgen(js_name = dismissReminders)]
pub fn dismiss_reminders(items: String) -> Answer {
    let app = app();
    pim::reminders::dismiss_reminders(&app, &BrowserClock, &parse::<Vec<_>>(&items)?)
        .map_err(fail)?;
    // A follow-up's reminder is a keyword change.
    app::run_queue(&app);
    json(&())
}

#[wasm_bindgen(js_name = snoozeReminders)]
pub fn snooze_reminders(items: String) -> Answer {
    let app = app();
    pim::reminders::snooze_reminders(&app, &BrowserClock, &parse::<Vec<_>>(&items)?)
        .map_err(fail)?;
    app::run_queue(&app);
    json(&())
}

#[wasm_bindgen(js_name = listAddressBooks)]
pub fn list_address_books(account_id: f64) -> Answer {
    json(&pim::contacts::list_address_books(&app(), id(account_id)).map_err(fail)?)
}

#[wasm_bindgen(js_name = listContacts)]
pub fn list_contacts(account_id: f64, book_id: f64, query: String) -> Answer {
    json(&pim::contacts::list_contacts(&app(), id(account_id), id(book_id), query).map_err(fail)?)
}

#[wasm_bindgen(js_name = getContact)]
pub fn get_contact(contact_id: f64) -> Answer {
    json(&pim::contacts::get_contact(&app(), id(contact_id)).map_err(fail)?)
}

#[wasm_bindgen(js_name = findContact)]
pub fn find_contact(account_id: f64, email: String) -> Answer {
    json(&pim::contacts::find_contact(&app(), id(account_id), email).map_err(fail)?)
}

#[wasm_bindgen(js_name = createContact)]
pub fn create_contact(account_id: f64, book_id: f64, input: String) -> Answer {
    json(
        &pim::contacts::create_contact(&app(), id(account_id), id(book_id), parse(&input)?)
            .map_err(fail)?,
    )
}

#[wasm_bindgen(js_name = updateContact)]
pub fn update_contact(contact_id: f64, input: String) -> Answer {
    pim::contacts::update_contact(&app(), id(contact_id), parse(&input)?).map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = deleteContact)]
pub fn delete_contact(contact_id: f64) -> Answer {
    pim::contacts::delete_contact(&app(), id(contact_id)).map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = createGroup)]
pub fn create_group(account_id: f64, book_id: f64, name: String) -> Answer {
    json(&pim::contacts::create_group(&app(), id(account_id), id(book_id), name).map_err(fail)?)
}

#[wasm_bindgen(js_name = renameGroup)]
pub fn rename_group(group_id: f64, name: String) -> Answer {
    pim::contacts::rename_group(&app(), id(group_id), name).map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = setGroupMembers)]
pub fn set_group_members(group_id: f64, member_ids: Vec<f64>) -> Answer {
    pim::contacts::set_group_members(
        &app(),
        id(group_id),
        member_ids.into_iter().map(id).collect(),
    )
    .map_err(fail)?;
    json(&())
}

#[wasm_bindgen(js_name = searchPim)]
pub fn search_pim(account_id: f64, query: String, zone: String) -> Answer {
    json(&pim::search::search_pim(&app(), id(account_id), query, zone).map_err(fail)?)
}

#[wasm_bindgen(js_name = contactRecentMail)]
pub fn contact_recent_mail(contact_id: f64, limit: u32) -> Answer {
    json(&pim::contacts::contact_recent_mail(&app(), id(contact_id), limit).map_err(fail)?)
}

#[wasm_bindgen(js_name = contactUpcomingEvents)]
pub fn contact_upcoming_events(contact_id: f64, zone: String, limit: u32) -> Answer {
    json(
        &pim::contacts::contact_upcoming_events(&app(), id(contact_id), &zone, limit)
            .map_err(fail)?,
    )
}

// ---- sharing (cards p4-16, p4-17) -------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareRowDto {
    principal_id: String,
    name: String,
    email: Option<String>,
    preset: Option<&'static str>,
    pending: bool,
}

fn share_rows(rows: Vec<nomailer_core::share::ShareRow>) -> Vec<ShareRowDto> {
    rows.into_iter()
        .map(|r| ShareRowDto {
            principal_id: r.principal,
            name: r.name,
            email: r.email,
            preset: r.preset.map(nomailer_core::share::SharePreset::as_str),
            pending: r.pending,
        })
        .collect()
}

fn parse_preset(
    target: nomailer_core::share::ShareTarget,
    preset: Option<&str>,
) -> Result<Option<nomailer_core::share::Rights>, JsValue> {
    match preset {
        None | Some("") => Ok(None),
        Some(p) => nomailer_core::share::SharePreset::parse(p)
            .map(|p| Some(nomailer_core::share::preset_rights(target, p)))
            .ok_or_else(|| fail("Choose a permission level.".to_owned())),
    }
}

/// Principals belong to the user's own account; a linked account looks them
/// up through its parent.
fn directory_of(account: AccountId) -> Result<AccountId, JsValue> {
    let stored = app()
        .store
        .account(account)
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("The account no longer exists.".to_owned()))?;
    Ok(stored.parent.unwrap_or(account))
}

#[wasm_bindgen(js_name = folderShares)]
pub fn folder_shares(mailbox_id: f64) -> Answer {
    let app = app();
    let folder = app
        .store
        .mailbox(MailboxId(id(mailbox_id)))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("This folder no longer exists.".to_owned()))?;
    let shares = folder.access.and_then(|a| a.share_with).unwrap_or_default();
    let principals = app
        .store
        .principals(directory_of(folder.account)?)
        .map_err(|e| fail(store_error(&e)))?;
    let pending =
        nomailer_core::share::pending_folder_shares(&app.store, folder.account, &folder.remote_id)
            .map_err(|e| fail(store_error(&e)))?;
    json(&share_rows(nomailer_core::share::share_rows(
        nomailer_core::share::ShareTarget::Mailbox,
        &shares,
        &principals,
        &pending,
    )))
}

#[wasm_bindgen(js_name = collectionShares)]
pub fn collection_shares(collection_id: f64) -> Answer {
    use nomailer_core::pim::PimStore;
    let app = app();
    let c = app
        .store
        .collection(nomailer_core::pim::CollectionId(id(collection_id)))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("This calendar or address book no longer exists.".to_owned()))?;
    let target = match c.kind {
        nomailer_core::backend::pim::PimKind::Calendar => {
            nomailer_core::share::ShareTarget::Calendar
        }
        nomailer_core::backend::pim::PimKind::Contacts => {
            nomailer_core::share::ShareTarget::AddressBook
        }
    };
    let principals = app
        .store
        .principals(directory_of(c.account)?)
        .map_err(|e| fail(store_error(&e)))?;
    let pending = c.pending_shares.keys().cloned().collect();
    json(&share_rows(nomailer_core::share::share_rows(
        target,
        &c.effective_shares(),
        &principals,
        &pending,
    )))
}

#[wasm_bindgen(js_name = shareFolder)]
pub fn share_folder(mailbox_id: f64, principal_id: String, preset: Option<String>) -> Answer {
    let rights = parse_preset(
        nomailer_core::share::ShareTarget::Mailbox,
        preset.as_deref(),
    )?;
    queued(nomailer_core::share::share_mailbox(
        &app().store,
        &BrowserClock,
        MailboxId(id(mailbox_id)),
        &principal_id,
        rights.as_ref(),
    ))
}

#[wasm_bindgen(js_name = shareCollection)]
pub fn share_collection(
    collection_id: f64,
    principal_id: String,
    preset: Option<String>,
) -> Answer {
    use nomailer_core::pim::PimStore;
    use nomailer_core::pim::ops::PimError;
    let app = app();
    let c = app
        .store
        .collection(nomailer_core::pim::CollectionId(id(collection_id)))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("This calendar or address book no longer exists.".to_owned()))?;
    let target = match c.kind {
        nomailer_core::backend::pim::PimKind::Calendar => {
            nomailer_core::share::ShareTarget::Calendar
        }
        nomailer_core::backend::pim::PimKind::Contacts => {
            nomailer_core::share::ShareTarget::AddressBook
        }
    };
    let rights = parse_preset(target, preset.as_deref())?;
    nomailer_core::share::share_collection(
        &app.store,
        &BrowserClock,
        c.id,
        &principal_id,
        rights.as_ref(),
    )
    .map_err(|e| {
        fail(match e {
            PimError::ReadOnly => "You cannot share this calendar or address book.".to_owned(),
            PimError::NotFound => "This calendar or address book no longer exists.".to_owned(),
            PimError::Invalid(why) => why.to_owned(),
            PimError::Store(e) => store_error(&e),
        })
    })?;
    app::run_queue(&app);
    json(&())
}

#[derive(Serialize)]
struct PrincipalDto {
    id: String,
    name: String,
    email: Option<String>,
    kind: &'static str,
}

#[wasm_bindgen(js_name = searchPrincipals)]
pub async fn search_principals(account_id: f64, text: String) -> Answer {
    use nomailer_core::backend::mail::MailError;
    let app = app();
    let account = directory_of(AccountId(id(account_id)))?;
    let own = app
        .store
        .account(account)
        .map_err(|e| fail(store_error(&e)))?
        .map(|a| a.username.to_lowercase());
    let mut backend = app::connect(&app, account).await.map_err(fail)?;
    let found = nomailer_core::share::search_principals(&mut backend, &app.store, account, &text)
        .await
        .map_err(|e| {
            fail(match e {
                MailError::Rejected(_) => "Your server does not let you search its directory; \
                                           type the full address."
                    .to_owned(),
                MailError::Unsupported(_) => {
                    "Your server does not support sharing with other people.".to_owned()
                }
                other => queue::describe(&other),
            })
        })?;
    json(
        &found
            .into_iter()
            .filter(|p| p.email.as_ref().map(|e| e.to_lowercase()) != own)
            .map(|p| PrincipalDto {
                id: p.id,
                name: p.name,
                email: p.email,
                kind: p.kind.as_str(),
            })
            .collect::<Vec<_>>(),
    )
}

// ---- the organization's directory (card p4-21) -----------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryEntryDto {
    id: String,
    kind: &'static str,
    name: String,
    email: Option<String>,
    description: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryDto {
    /// `listed`, `refused`, `unsupported`, or `unknown` before the first
    /// listing.
    state: &'static str,
    refreshed_at: Option<i64>,
    entries: Vec<DirectoryEntryDto>,
}

fn directory_dto(account: AccountId) -> Result<DirectoryDto, JsValue> {
    let app = app();
    let dir = directory_of(account)?;
    let info = app
        .store
        .directory_state(dir)
        .map_err(|e| fail(store_error(&e)))?;
    let own = app
        .store
        .account(dir)
        .map_err(|e| fail(store_error(&e)))?
        .map(|a| a.username.to_lowercase());
    let entries = app
        .store
        .directory(dir)
        .map_err(|e| fail(store_error(&e)))?
        .into_iter()
        .filter(|p| p.email.as_ref().map(|e| e.to_lowercase()) != own || p.email.is_none())
        .map(|p| DirectoryEntryDto {
            id: p.id,
            kind: p.kind.as_str(),
            name: p.name,
            email: p.email,
            description: p.description,
        })
        .collect();
    Ok(DirectoryDto {
        state: info.map_or("unknown", |i| i.state.as_str()),
        refreshed_at: info.map(|i| i.refreshed_at),
        entries,
    })
}

/// The directory serving the account, from the store.
#[wasm_bindgen(js_name = directoryList)]
pub fn directory_list(account_id: f64) -> Answer {
    json(&directory_dto(AccountId(id(account_id)))?)
}

/// Reads the directory from the server now, then returns it.
#[wasm_bindgen(js_name = refreshDirectory)]
pub async fn refresh_directory(account_id: f64) -> Answer {
    use nomailer_core::shell::Clock;
    let app = app();
    let account = AccountId(id(account_id));
    let dir = directory_of(account)?;
    let mut backend = app::connect(&app, dir).await.map_err(fail)?;
    nomailer_core::directory::refresh(
        &mut backend,
        &app.store,
        dir,
        BrowserClock.now_unix_millis(),
        true,
    )
    .await
    .map_err(|e| fail(queue::describe(&e)))?;
    json(&directory_dto(account)?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SharedItemDto {
    name: String,
    preset: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LinkedSummaryDto {
    account_id: i64,
    name: String,
    owner_email: Option<String>,
    folders: Vec<SharedItemDto>,
    calendars: Vec<SharedItemDto>,
    address_books: Vec<SharedItemDto>,
}

#[wasm_bindgen(js_name = sharedWithMe)]
pub fn shared_with_me(account_id: f64) -> Answer {
    let items = |list: Vec<(String, Option<nomailer_core::share::SharePreset>)>| {
        list.into_iter()
            .map(|(name, preset)| SharedItemDto {
                name,
                preset: preset.map(nomailer_core::share::SharePreset::as_str),
            })
            .collect::<Vec<_>>()
    };
    let list = nomailer_core::share::linked_summaries(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(store_error(&e)))?;
    json(
        &list
            .into_iter()
            .map(|s| LinkedSummaryDto {
                account_id: s.account.0,
                name: s.name,
                owner_email: s.owner_email,
                folders: items(s.folders),
                calendars: items(s.calendars),
                address_books: items(s.address_books),
            })
            .collect::<Vec<_>>(),
    )
}
