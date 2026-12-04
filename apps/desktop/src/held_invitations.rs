//! Invitations, updates and cancellations sent as mail (iMIP) for a
//! calendar account whose server sends none (card p5-15, D83,
//! "Scheduling"), held until the calendar server has the change (card
//! ux-83).
//!
//! The messages go out through the paired mail account's queue, which is
//! not the queue of the calendar account. Queued at once, they would be
//! sent even when the calendar server refuses the event, which is then
//! rolled back and gone. So each change is held, with the event as it was
//! before and after it, in `held-invitations.json` beside the settings, and
//! is released to the mail queue once the calendar write is done:
//!
//! - The operation that writes the change still waits or runs: held.
//! - It failed (the change was refused and rolled back): dropped, nothing
//!   sent.
//! - It is gone: a saved event the server holds (it has a server id), or a
//!   deleted event that is gone, has its messages queued; otherwise nothing
//!   reached the server and nothing is sent.
//!
//! The file survives a restart, so a change saved offline is still told to
//! its attendees when the write is made later.
//!
//! The user's reply to someone else's meeting (`REPLY`) waits the same way
//! when the app sends it as mail (card ux-86): Accept and Tentative wait for
//! the calendar to hold the answer, Decline for the meeting to be gone. A
//! refused write sends no reply. An answer that writes nothing to the
//! calendar (declining a meeting it does not hold, proposing a new time) is
//! not held, and an account whose server sends the reply itself has nothing
//! to hold.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nomailer_core::model::{AccountId, OperationId, OperationKind, OperationState};
use nomailer_core::pim::event::ParticipationStatus;
use nomailer_core::pim::{ObjectId, PimStore, StoredObject, invite, itip};
use nomailer_core::shell::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::logging;
use crate::mail::App;
use crate::platform::{OsRandom, SystemClock};

const FILE: &str = "held-invitations.json";

/// One change's messages, waiting for the calendar write.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Held {
    /// The calendar account and the event.
    account: i64,
    object: i64,
    /// The operation that writes the change; `None` when none was queued
    /// (nothing changed) or the queue already ran it.
    op: Option<i64>,
    /// The mail account that sends the messages.
    mail: i64,
    before: Option<Map<String, Value>>,
    after: Option<Map<String, Value>>,
    /// The user's reply to someone else's meeting, in place of the
    /// organizer's messages (card ux-86). Absent in files written before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply: Option<Reply>,
}

/// A reply held for the calendar write of the answer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Reply {
    /// The meeting the reply answers, as the organizer sent it or as the
    /// calendar holds it.
    invitation: Map<String, Value>,
    /// The user as the meeting's attendee.
    email: String,
    name: Option<String>,
    /// The answer's JSCalendar value: `accepted`, `tentative` or
    /// `declined`.
    status: String,
    /// The answer removes the meeting from the calendar.
    removes: bool,
}

impl Reply {
    fn status(&self) -> ParticipationStatus {
        match self.status.as_str() {
            "accepted" => ParticipationStatus::Accepted,
            "tentative" => ParticipationStatus::Tentative,
            "declined" => ParticipationStatus::Declined,
            other => ParticipationStatus::Other(other.to_owned()),
        }
    }

    /// Whether the calendar server's copy `object` holds the answer.
    fn reached(&self, object: Option<&StoredObject>) -> bool {
        if self.removes {
            return object.is_none();
        }
        object.is_some_and(|o| {
            o.remote_id.is_some()
                && !o.deleted
                && o.server.as_ref().is_some_and(|s| {
                    invite::status_of(s, std::slice::from_ref(&self.email)).as_ref()
                        == Some(&self.status())
                })
        })
    }
}

/// What to do with a held change now.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Wait,
    Send,
    Drop,
}

/// The held changes of each data directory, read from the file once.
/// Held while a release takes and queues messages.
static RELEASING: Mutex<()> = Mutex::new(());

static HELD: Mutex<Option<HashMap<PathBuf, Vec<Held>>>> = Mutex::new(None);

fn path(app: &App) -> PathBuf {
    app.settings.dir().join(FILE)
}

fn read(path: &Path) -> Vec<Held> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write(path: &Path, list: &[Held]) -> Result<(), String> {
    if list.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let json = serde_json::to_vec(list).map_err(|e| e.to_string())?;
    // Written aside and renamed, so a crash never leaves half a file.
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, json).map_err(|e| e.to_string())?;
    std::fs::rename(&partial, path).map_err(|e| e.to_string())
}

/// Runs `f` on the held list of `app`'s data directory and writes it back
/// when `f` changed it.
fn with_list<T>(app: &App, f: impl FnOnce(&mut Vec<Held>) -> T) -> Result<T, String> {
    let path = path(app);
    let mut guard = HELD
        .lock()
        .map_err(|_| "The invitations could not be kept.".to_owned())?;
    let all = guard.get_or_insert_with(HashMap::new);
    let list = all.entry(path.clone()).or_insert_with(|| read(&path));
    let before = list.clone();
    let out = f(list);
    if *list != before
        && let Err(e) = write(&path, list)
    {
        // Kept in memory: the messages still go out in this app run.
        logging::warn("calendar", &format!("held invitations not saved: {e}"));
    }
    Ok(out)
}

/// The newest operation that writes `object` and has not failed: an
/// earlier refusal of the same event stays listed until the user dismisses
/// it.
fn newest_op(app: &App, account: AccountId, object: ObjectId) -> Option<OperationId> {
    app.store
        .operations(account)
        .unwrap_or_default()
        .into_iter()
        .filter(|op| op.state != OperationState::Failed)
        .filter(|op| writes(&op.kind, object))
        .map(|op| op.id)
        .max_by_key(|id| id.0)
}

fn writes(kind: &OperationKind, object: ObjectId) -> bool {
    match kind {
        OperationKind::SaveObject { object: o, .. }
        | OperationKind::DestroyObject { object: o, .. } => *o == object,
        _ => false,
    }
}

/// The event's `sequence` (RFC 8984 section 4.1.7); 0 when absent.
fn sequence(body: &Map<String, Value>) -> u64 {
    body.get("sequence").and_then(Value::as_u64).unwrap_or(0)
}

fn verdict(app: &App, held: &Held) -> Verdict {
    let account = AccountId(held.account);
    if let Some(op) = held.op {
        // The same id and the same event: an id freed by a finished
        // operation may be given to another one.
        let state = app
            .store
            .operations(account)
            .unwrap_or_default()
            .into_iter()
            .find(|o| o.id.0 == op && writes(&o.kind, ObjectId(held.object)))
            .map(|o| o.state);
        match state {
            Some(OperationState::Failed) => return Verdict::Drop,
            Some(_) => return Verdict::Wait,
            None => {}
        }
    }
    let object = app.store.object(ObjectId(held.object)).ok().flatten();
    let reached = match (&held.reply, &held.after) {
        // A reply: the server's copy holds the answer. A refused write is
        // rolled back to the answer before, which is not sent.
        (Some(reply), _) => reply.reached(object.as_ref()),
        // Saved: the server holds the event, at this change's sequence or
        // a later one. A refused earlier write rolls back later edits too,
        // whose own operation then finds nothing to write.
        (None, Some(after)) => object.is_some_and(|o| {
            o.remote_id.is_some()
                && !o.deleted
                && o.server
                    .as_ref()
                    .is_some_and(|s| sequence(s) >= sequence(after))
        }),
        // Deleted: the server no longer has it.
        (None, None) => object.is_none(),
    };
    if reached {
        Verdict::Send
    } else {
        Verdict::Drop
    }
}

/// Holds the messages of a change to `object` until the calendar server
/// has it, then queues them in `mail`'s queue. Call after the change is
/// queued and before the queue is woken, so the operation is still there to
/// be found.
pub fn hold(
    app: &App,
    mail: AccountId,
    object: ObjectId,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
) -> Result<(), String> {
    // An event deleted before the server ever had it is gone at once:
    // nobody was invited, so nobody is told.
    let Some(account) = app.store.object(object).ok().flatten().map(|o| o.account) else {
        return Ok(());
    };
    let held = Held {
        account: account.0,
        object: object.0,
        op: newest_op(app, account, object).map(|o| o.0),
        mail: mail.0,
        before: before.cloned(),
        after: after.cloned(),
        reply: None,
    };
    with_list(app, |list| list.push(held))
        .map_err(|e| format!("The event was saved, but the invitations were not sent: {e}"))?;
    release(app);
    Ok(())
}

/// What [`hold_reply`] did with a reply.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplyHold {
    /// Held until the calendar write is done.
    Held,
    /// Nothing waits: a Decline of a meeting the server never had (gone
    /// from the store at once). The caller sends the reply now.
    SendNow,
    /// The answer's copy is already gone: the queue refused and rolled
    /// back its creation before it could be held. Nothing is sent.
    Dropped,
}

/// Holds the user's reply to someone else's meeting `object` until the
/// calendar server has the answer (card ux-86), then queues it in `mail`'s
/// queue. `removes` when the answer deletes the meeting (Decline). Call
/// after the answer is queued and before the queue is woken.
///
/// An earlier held reply to the same meeting that waits for the same write
/// is replaced: the write carries only the last answer, so only its reply
/// is sent.
pub fn hold_reply(
    app: &App,
    mail: AccountId,
    object: ObjectId,
    invitation: &Map<String, Value>,
    me: &itip::Attendee,
    status: &ParticipationStatus,
    removes: bool,
) -> Result<ReplyHold, String> {
    let Some(account) = app.store.object(object).ok().flatten().map(|o| o.account) else {
        return Ok(if removes {
            ReplyHold::SendNow
        } else {
            ReplyHold::Dropped
        });
    };
    let op = newest_op(app, account, object).map(|o| o.0);
    let held = Held {
        account: account.0,
        object: object.0,
        op,
        mail: mail.0,
        before: None,
        after: None,
        reply: Some(Reply {
            invitation: invitation.clone(),
            email: me.email.clone(),
            name: me.name.clone(),
            status: status.as_str().to_owned(),
            removes,
        }),
    };
    with_list(app, |list| {
        if op.is_some() {
            list.retain(|h| !(h.reply.is_some() && h.object == object.0 && h.op == op));
        }
        list.push(held);
    })
    .map_err(|e| format!("Your answer was saved, but it was not sent: {e}"))?;
    release(app);
    Ok(ReplyHold::Held)
}

/// Queues the messages of a held change whose calendar write is done.
fn queue(app: &App, held: &Held) -> Result<(), itip::ItipError> {
    let mail = AccountId(held.mail);
    match &held.reply {
        Some(reply) => itip::queue(
            &app.store,
            &OsRandom,
            &SystemClock,
            mail,
            &reply.invitation,
            &itip::Attendee {
                email: reply.email.clone(),
                name: reply.name.clone(),
            },
            &itip::Answer::Reply(reply.status()),
        )
        .map(|_| ()),
        None => itip::queue_organizer(
            &app.store,
            &OsRandom,
            &SystemClock,
            mail,
            held.before.as_ref(),
            held.after.as_ref(),
        )
        .map(|_| ()),
    }
}

/// Queues the messages of every held change whose calendar write is done,
/// and drops those whose write was refused. Called after each queue run
/// and on start.
pub fn release(app: &App) {
    // One release at a time, so messages are queued in the order held.
    let _releasing = RELEASING.lock();
    let ready = with_list(app, |list| {
        let mut ready = Vec::new();
        let mut keep = Vec::new();
        // In order, so the messages of one event go out as it changed; a
        // change waits while an earlier one of the same event waits.
        let mut waiting: Vec<i64> = Vec::new();
        for held in list.drain(..) {
            if waiting.contains(&held.object) {
                keep.push(held);
                continue;
            }
            match verdict(app, &held) {
                Verdict::Wait => {
                    waiting.push(held.object);
                    keep.push(held);
                }
                Verdict::Send => ready.push(held),
                Verdict::Drop => logging::info(
                    "calendar",
                    &format!(
                        "event {}: the calendar server does not have the change; its {} not sent",
                        held.object,
                        if held.reply.is_some() {
                            "reply is"
                        } else {
                            "invitations are"
                        }
                    ),
                ),
            }
        }
        *list = keep;
        ready
    })
    .unwrap_or_default();
    if ready.is_empty() {
        return;
    }
    for held in ready {
        if let Err(e) = queue(app, &held) {
            logging::warn(
                "calendar",
                &format!("event {}: messages not queued: {e}", held.object),
            );
        }
    }
    app.wake_queue();
}

/// The number of held changes, for tests.
#[cfg(test)]
pub fn count(app: &App) -> usize {
    with_list(app, |list| list.len()).unwrap_or_default()
}

/// Forgets the held list in memory, as a restart does; the file stays.
#[cfg(test)]
pub fn forget(app: &App) {
    if let Ok(mut guard) = HELD.lock()
        && let Some(all) = guard.as_mut()
    {
        all.remove(&path(app));
    }
}

#[cfg(test)]
mod tests {
    //! The calendar write and the messages of a calendar account whose
    //! server sends none, with the DAV backend on a scripted `HttpClient`
    //! (synthetic answers in the shapes a CalDAV server without scheduling
    //! gives) and the shell's own store.

    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use nomailer_backend_dav::{DavAccount, DavAddress};
    use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId};
    use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
    use nomailer_core::model::NewAccount;
    use nomailer_core::pim::{CollectionId, ops};
    use nomailer_core::shell::HttpClient;
    use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
    use serde_json::json;

    const DAV_URL: &str = "dav://dav.example.test/?cal=https%3A%2F%2Fdav.example.test%2Fu%2F&address=ann%40example.test&via=manual&sched=none";
    const MAIL_URL: &str = "imap://mail.example.test/";
    const WORK: &str = "/u/work/";

    fn now<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the scripted client never waits"),
        }
    }

    /// A request as the server saw it: method, `If-Match`, body.
    type Seen = (String, Option<String>, String);

    #[derive(Default)]
    struct Scripted {
        responses: RefCell<VecDeque<(u16, String)>>,
        sent: RefCell<Vec<String>>,
        seen: RefCell<Vec<Seen>>,
    }

    impl Scripted {
        fn answers(codes: &[u16]) -> Self {
            Self::with(&codes.iter().map(|c| (*c, "")).collect::<Vec<_>>())
        }

        fn with(answers: &[(u16, &str)]) -> Self {
            Self {
                responses: RefCell::new(
                    answers.iter().map(|(c, b)| (*c, (*b).to_owned())).collect(),
                ),
                ..Self::default()
            }
        }
    }

    impl HttpClient for &Scripted {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.sent.borrow_mut().push(request.method.clone());
            let if_match = request
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("If-Match"))
                .map(|(_, v)| v.clone());
            self.seen.borrow_mut().push((
                request.method.clone(),
                if_match,
                String::from_utf8_lossy(&request.body).into_owned(),
            ));
            let (status, body) = self
                .responses
                .borrow_mut()
                .pop_front()
                .ok_or_else(|| HttpError::Network("no scripted response".into()))?;
            Ok(HttpResponse {
                status,
                headers: vec![("ETag".into(), "\"1\"".into())],
                body: body.into_bytes(),
            })
        }
    }

    struct Env {
        app: App,
        dir: std::path::PathBuf,
        dav: AccountId,
        mail: AccountId,
        work: CollectionId,
    }

    impl Drop for Env {
        fn drop(&mut self) {
            forget(&self.app);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Env {
        /// A calendar account without server scheduling, paired with a
        /// mail account that sends for the organizer.
        fn new(name: &str) -> Self {
            let (app, dir) = crate::dev_server_account_settings_test::test_app(name);
            let add = |name: &str, url: &str| {
                app.store
                    .create_account(&NewAccount {
                        name: name.into(),
                        session_url: url.into(),
                        username: "ann@example.test".into(),
                    })
                    .unwrap()
            };
            let mail = add("Mail", MAIL_URL);
            app.store
                .replace_identities(
                    mail,
                    &[RemoteIdentity {
                        id: RemoteIdentityId("i".into()),
                        name: Some("Ann".into()),
                        email: "ann@example.test".into(),
                        text_signature: String::new(),
                        html_signature: String::new(),
                    }],
                )
                .unwrap();
            let dav = add("Calendar", DAV_URL);
            app.settings
                .update(|s| s.imip_accounts.push(dav.0))
                .unwrap();
            app.store
                .set_account_pairing(dav, Some(mail), true)
                .unwrap();
            app.store
                .replace_collections(
                    dav,
                    PimKind::Calendar,
                    &[RemoteCollection {
                        id: RemoteCollectionId(WORK.into()),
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
            Self {
                app,
                dir,
                dav,
                mail,
                work,
            }
        }

        /// Runs the calendar account's queue once against `http`, then
        /// releases what it allows, as the runner does.
        fn run(&self, http: &Scripted) {
            let address = DavAddress::parse(DAV_URL).unwrap();
            let mut b = DavAccount::new(http, address, "ann", "synthetic", 0);
            now(ops::run_due(
                &mut b,
                &self.app.store,
                &SystemClock,
                self.dav,
            ))
            .unwrap();
            release(&self.app);
        }

        /// Messages queued in the mail account's queue.
        fn sends(&self) -> usize {
            self.app
                .store
                .operations(self.mail)
                .unwrap()
                .iter()
                .filter(|o| matches!(o.kind, OperationKind::Send(_)))
                .count()
        }

        fn meeting(&self) -> ObjectId {
            let body = json!({
                "title": "Synthetic meeting",
                "start": "2027-03-01T09:00:00",
                "timeZone": "Europe/Berlin",
                "duration": "PT1H",
                "organizerCalendarAddress": "mailto:ann@example.test",
                "participants": {
                    "o": {"@type": "Participant", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
                    "b": {"@type": "Participant", "sendTo": {"imip": "mailto:bob@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action"}
                }
            });
            let Value::Object(body) = body else {
                unreachable!()
            };
            ops::create_object_notify(
                &self.app.store,
                &OsRandom,
                &SystemClock,
                self.dav,
                PimKind::Calendar,
                &[self.work],
                body,
                false,
            )
            .unwrap()
        }

        fn body(&self, id: ObjectId) -> Map<String, Value> {
            self.app.store.object(id).unwrap().unwrap().effective()
        }
    }

    #[test]
    fn a_refused_create_sends_no_invitation() {
        let env = Env::new("ux83-refused");
        let id = env.meeting();
        hold(&env.app, env.mail, id, None, Some(&env.body(id))).unwrap();
        assert_eq!(env.sends(), 0, "nothing goes out before the write");
        // The server refuses the event (`403` to the `PUT`).
        let http = Scripted::answers(&[403]);
        env.run(&http);
        assert_eq!(*http.sent.borrow(), ["PUT"]);
        assert_eq!(env.sends(), 0, "the refused event is not announced");
        assert_eq!(count(&env.app), 0);
    }

    #[test]
    fn an_accepted_create_sends_the_invitation_once() {
        let env = Env::new("ux83-accepted");
        let id = env.meeting();
        hold(&env.app, env.mail, id, None, Some(&env.body(id))).unwrap();
        // Not written yet: the invitation waits.
        release(&env.app);
        assert_eq!(env.sends(), 0);
        assert_eq!(count(&env.app), 1);
        // A restart in between: the held invitation is read from the file.
        forget(&env.app);
        let http = Scripted::answers(&[201]);
        let address = DavAddress::parse(DAV_URL).unwrap();
        let mut b = DavAccount::new(&http, address, "ann", "synthetic", 0);
        now(ops::run_due(&mut b, &env.app.store, &SystemClock, env.dav)).unwrap();
        assert_eq!(*http.sent.borrow(), ["PUT"]);
        release(&env.app);
        assert_eq!(env.sends(), 1, "one invitation, to the one attendee");
        assert_eq!(count(&env.app), 0);
        release(&env.app);
        assert_eq!(env.sends(), 1, "sent once");
    }

    #[test]
    fn a_cancellation_waits_for_the_deletion() {
        let env = Env::new("ux83-cancel");
        let id = env.meeting();
        env.run(&Scripted::answers(&[201]));
        let before = env.body(id);
        // The deletion is refused: the event is back and nobody is told.
        ops::delete_object_notify(&env.app.store, &SystemClock, id, false).unwrap();
        hold(&env.app, env.mail, id, Some(&before), None).unwrap();
        env.run(&Scripted::answers(&[403]));
        assert_eq!(env.sends(), 0);
        assert!(!env.app.store.object(id).unwrap().unwrap().deleted);
        // Deleted again, and the server agrees: the cancellation goes out.
        ops::delete_object_notify(&env.app.store, &SystemClock, id, false).unwrap();
        hold(&env.app, env.mail, id, Some(&before), None).unwrap();
        assert_eq!(env.sends(), 0);
        env.run(&Scripted::answers(&[204]));
        assert!(env.app.store.object(id).unwrap().is_none());
        assert_eq!(env.sends(), 1);
    }

    #[test]
    fn an_update_waits_for_its_write() {
        for (code, sent) in [(403, 0), (404, 0)] {
            let env = Env::new(&format!("ux83-update-{code}"));
            let id = env.meeting();
            env.run(&Scripted::answers(&[201]));
            let before = env.body(id);
            let mut after = before.clone();
            after.insert("title".into(), json!("Synthetic review"));
            ops::edit_object_notify(&env.app.store, &SystemClock, id, after.clone(), false)
                .unwrap();
            hold(&env.app, env.mail, id, Some(&before), Some(&after)).unwrap();
            assert_eq!(env.sends(), 0);
            // The read before the write: refused (`403`, rolled back) or
            // gone (`404`, deleted elsewhere meanwhile).
            env.run(&Scripted::answers(&[code]));
            assert_eq!(env.sends(), sent, "answer {code}");
            assert_eq!(count(&env.app), 0, "answer {code}");
        }
    }

    /// Founder report on card ux-83: an organizer's change to a meeting in
    /// a calendar whose server does not schedule. The change is read and
    /// written back with `If-Match`, with the raised `SEQUENCE`, and then
    /// one updated invitation with the same `UID` goes out by mail.
    #[test]
    fn an_organizers_update_is_written_then_sent() {
        let env = Env::new("ux83-organizer-update");
        let id = env.meeting();
        let created = Scripted::answers(&[201]);
        env.run(&created);
        // What the server stores is what the create wrote.
        let stored = created.seen.borrow()[0].2.clone();
        let created_body = env.body(id);
        let object = env.app.store.object(id).unwrap().unwrap();
        let f = nomailer_core::pim::edit::fields(&object.effective());
        let changes = nomailer_core::pim::edit::EventChanges {
            title: "Synthetic review".into(),
            description: f.description,
            location: f.location,
            start: f.start,
            end: f.end,
            time_zone: f.time_zone,
            all_day: f.all_day,
            repeat: nomailer_core::pim::edit::Choice::Keep,
            reminder_minutes: nomailer_core::pim::edit::Choice::Keep,
            categories: None,
            show_as: None,
            private: None,
        };
        crate::calendar::update_inner(
            &env.app,
            &object,
            None,
            crate::calendar::Scope::Series,
            changes,
            None,
            None,
            None,
            Some(true),
        )
        .unwrap();
        assert_eq!(env.sends(), 0, "the update waits for the write");
        let http = Scripted::with(&[(200, &stored), (204, "")]);
        env.run(&http);
        let seen = http.seen.borrow();
        let methods: Vec<&str> = seen.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(methods, ["GET", "PUT"]);
        assert_eq!(seen[1].1.as_deref(), Some("\"1\""));
        let put = &seen[1].2;
        assert!(put.contains("SUMMARY:Synthetic review"));
        assert!(
            put.contains("SEQUENCE:1"),
            "the copy on the server keeps it"
        );
        let unfolded = put.replace("\r\n ", "").replace("\n ", "");
        assert!(unfolded.contains("ORGANIZER") && unfolded.contains("mailto:bob@example.test"));
        assert!(env.app.store.object(id).unwrap().unwrap().patch.is_empty());
        // One updated invitation, to the attendee, same UID, next sequence.
        assert_eq!(env.sends(), 1);
        let uid = env.app.store.object(id).unwrap().unwrap().uid;
        let drafts: Vec<_> = env
            .app
            .store
            .operations(env.mail)
            .unwrap()
            .into_iter()
            .filter_map(|o| match o.kind {
                OperationKind::Send(d) => Some(d),
                _ => None,
            })
            .collect();
        let draft = env.app.store.draft(drafts[0]).unwrap().unwrap();
        assert!(draft.content.subject.starts_with("Updated invitation:"));
        let part = &env.app.store.draft_attachments(drafts[0]).unwrap()[0];
        assert!(part.content_type.contains("method=REQUEST"));
        let ics = env
            .app
            .store
            .draft_attachment_data(part.id)
            .unwrap()
            .unwrap();
        let ics = String::from_utf8(ics).unwrap();
        assert!(ics.contains(&format!("UID:{uid}")));
        assert!(ics.contains("SEQUENCE:1"));
        assert!(ics.contains("SUMMARY:Synthetic review"));
        assert!(ics.contains("METHOD:REQUEST"));
        assert!(!ics.contains("DTSTAMP:1970"), "stamped when sent");
        // The attendee's side reads it as a newer version of the meeting it
        // accepted, from the same organizer, so Accept may apply it.
        let invitation = nomailer_core::pim::invite::parse(ics.as_bytes()).unwrap();
        assert_eq!(invitation.method, "REQUEST");
        assert_eq!(invitation.view.uid.as_deref(), Some(uid.as_str()));
        assert_eq!(
            invitation.view.organizer.as_deref(),
            Some("ann@example.test")
        );
        assert_eq!(
            nomailer_core::pim::invite::may_change(
                &created_body,
                &invitation,
                &["bob@example.test".into()]
            ),
            Ok(())
        );
    }

    #[test]
    fn deleting_a_meeting_the_server_never_had_tells_nobody() {
        let env = Env::new("ux83-local-delete");
        let id = env.meeting();
        let before = env.body(id);
        hold(&env.app, env.mail, id, None, Some(&before)).unwrap();
        ops::delete_object_notify(&env.app.store, &SystemClock, id, false).unwrap();
        assert!(env.app.store.object(id).unwrap().is_none());
        hold(&env.app, env.mail, id, Some(&before), None).unwrap();
        release(&env.app);
        assert_eq!(env.sends(), 0);
        assert_eq!(count(&env.app), 0);
    }

    /// An edit made while an earlier one is being written is rolled back
    /// with it when the server refuses the earlier one; its own operation
    /// then writes nothing, and its update is not sent either.
    #[test]
    fn an_edit_rolled_back_with_an_earlier_refusal_sends_nothing() {
        let env = Env::new("ux83-rolled-back");
        let id = env.meeting();
        env.run(&Scripted::answers(&[201]));
        let base = env.body(id);
        let edit = |title: &str, seq: u64, before: &Map<String, Value>| {
            let mut after = before.clone();
            after.insert("title".into(), json!(title));
            after.insert("sequence".into(), json!(seq));
            ops::edit_object_notify(&env.app.store, &SystemClock, id, after.clone(), false)
                .unwrap();
            hold(&env.app, env.mail, id, Some(before), Some(&after)).unwrap();
            after
        };
        let first = edit("First", 1, &base);
        let a = newest_op(&env.app, env.dav, id).unwrap();
        assert!(env.app.store.begin_attempt(a).unwrap(), "in flight");
        edit("Second", 2, &first);
        // The server refuses the first write: both edits are rolled back.
        env.app.store.fail_operation(a, "refused").unwrap();
        ops::roll_back(&env.app.store, id).unwrap();
        // The second operation finds nothing to write.
        env.run(&Scripted::default());
        assert_eq!(env.body(id)["title"], base["title"]);
        assert_eq!(env.sends(), 0);
        assert_eq!(count(&env.app), 0);
    }
}
