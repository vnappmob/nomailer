//! Push over EventSource, or IDLE for an IMAP account: one thread per
//! account holds the server's push stream and runs the incremental sync
//! when it signals a change.
//!
//! The core's [`PushScheduler`] decides when to sync and when to reconnect;
//! this module supplies the stream, the waiting and the randomness. After a
//! sync it started, it emits `mail-changed` with the account id, or
//! `pim-changed` after a sync of only calendars or contacts; the UI reads
//! the store again. See "P1: push over EventSource" (with "Push for calendars
//! and contacts") and, for IDLE, "P5: IMAP account (early, D33)" in the
//! architecture document.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nomailer_backend_imap::{InboxWatch, WatchEvent};
use nomailer_backend_jmap::JmapClient;
use nomailer_backend_jmap::push::{EventStream, StateChange, Subscription};
use nomailer_core::model::AccountId;
use nomailer_core::push::{PING_SECONDS, PushAction, PushScheduler, SyncKinds};
use nomailer_core::shell::{Clock, HttpClient, Store};
use tauri::{AppHandle, Emitter};

use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::platform::SystemClock;

/// The event the UI listens to.
pub const MAIL_CHANGED: &str = "mail-changed";

/// The event the UI listens to for calendars and contacts (card p4-10).
pub const PIM_CHANGED: &str = "pim-changed";

/// The payload of [`PIM_CHANGED`]: what a background sync brought up to
/// date.
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PimChangedEvent {
    pub account_id: i64,
    pub calendar: bool,
    pub contacts: bool,
}

/// What to tell the UI about calendars and contacts after a sync of
/// `kinds`; `None` when neither was synced.
pub(crate) fn pim_event(id: AccountId, kinds: SyncKinds) -> Option<PimChangedEvent> {
    (kinds.calendar || kinds.contacts).then_some(PimChangedEvent {
        account_id: id.0,
        calendar: kinds.calendar,
        contacts: kinds.contacts,
    })
}

/// The event that carries the outcome of a sync the shell started itself
/// when it failed, or when it succeeded after a failure (card ux-05).
pub const SYNC_ERROR: &str = "sync-error";

/// The payload of [`SYNC_ERROR`]: the error, or `None` when the account
/// syncs again.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncErrorEvent {
    pub account_id: i64,
    pub error: Option<crate::commands::FailureDto>,
}

/// What to tell the UI after a background sync, given whether the last one
/// failed: every failure, and the first success after one.
pub(crate) fn sync_event(
    id: AccountId,
    failed_before: bool,
    outcome: Result<(), mail::Failure>,
) -> Option<SyncErrorEvent> {
    match outcome {
        Err(f) => Some(SyncErrorEvent {
            account_id: id.0,
            error: Some(f.into()),
        }),
        Ok(()) if failed_before => Some(SyncErrorEvent {
            account_id: id.0,
            error: None,
        }),
        Ok(()) => None,
    }
}

/// Longest wait between looks at the thread's messages.
const MAX_WAIT: Duration = Duration::from_secs(30);

/// Longest single IDLE before it is ended and started again, so a dead
/// connection is noticed (the scheduler expects to hear from a stream).
const IDLE_SLICE: Duration = Duration::from_secs(25);

/// While IDLE watches the inbox, the other folders are looked at this
/// often: a mail sync, in which a folder whose status shows no change is
/// not selected (card p2-35, D79).
const POLL_MS: i64 = 5 * 60 * 1000;

/// Messages to an account's push thread.
pub(crate) enum Signal {
    /// The user's own sync succeeded: try push again if it was stopped.
    Enable,
}

/// The push threads, one per account.
pub struct Push {
    app: Arc<App>,
    handle: AppHandle,
    threads: Mutex<HashMap<AccountId, Sender<Signal>>>,
}

impl Push {
    pub fn new(app: Arc<App>, handle: AppHandle) -> Self {
        Self {
            app,
            handle,
            threads: Mutex::new(HashMap::new()),
        }
    }

    /// Starts push for every stored account.
    pub fn start_all(&self) {
        for account in self.app.store.accounts().unwrap_or_default() {
            self.watch(account.id);
        }
    }

    /// Starts push for an account unless it already runs.
    pub fn watch(&self, id: AccountId) {
        let Ok(mut threads) = self.threads.lock() else {
            return;
        };
        if threads.contains_key(&id) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        threads.insert(id, tx);
        let app = Arc::clone(&self.app);
        let handle = self.handle.clone();
        std::thread::spawn(move || {
            run(
                &AppHost {
                    app: &app,
                    handle: &handle,
                    id,
                    failed: std::cell::Cell::new(false),
                },
                &rx,
            );
        });
    }

    /// Forgets a removed account. Dropping the sender ends its thread, and
    /// a later account that gets the same row id (SQLite reuses the highest
    /// id) starts a thread of its own instead of finding a dead entry.
    pub fn unwatch(&self, id: AccountId) {
        if let Ok(mut threads) = self.threads.lock() {
            threads.remove(&id);
        }
        crate::freshness::forget(id);
        crate::side_steps::forget(id);
        crate::dav::forget(id);
    }

    /// Tells the account's thread that its credentials work again.
    pub fn enable(&self, id: AccountId) {
        if let Some(tx) = self.threads.lock().ok().and_then(|t| t.get(&id).cloned()) {
            let _ = tx.send(Signal::Enable);
        }
    }
}

/// What the push loop needs from the app; tests supply their own.
pub(crate) trait Host {
    /// The account still exists.
    fn exists(&self) -> bool;
    /// Runs the incremental sync of `kinds` and tells the UI.
    fn sync(&self, kinds: SyncKinds);
    /// The kinds the stream itself named for the sync about to run, as
    /// opposed to a catch-up or fallback sync (card p2-35).
    fn signalled(&self, _kinds: SyncKinds) {}
    /// Opens the push stream.
    fn open(&self) -> Result<Stream, OpenError>;
    /// The stream opened or closed (card p2-34).
    fn stream_open(&self, _open: bool) {}
}

/// The app's account, synced through the shared store and announced to
/// the UI with [`MAIL_CHANGED`].
struct AppHost<'a> {
    app: &'a App,
    handle: &'a AppHandle,
    id: AccountId,
    /// The last sync or stream this thread started failed and the UI was
    /// told; the next success tells it the error is gone.
    failed: std::cell::Cell<bool>,
}

impl AppHost<'_> {
    fn tell(&self, outcome: Result<(), mail::Failure>) {
        let failed = outcome.is_err();
        if let Some(event) = sync_event(self.id, self.failed.get(), outcome) {
            let _ = self.handle.emit(SYNC_ERROR, event);
        }
        self.failed.set(failed);
    }
}

impl Host for AppHost<'_> {
    fn exists(&self) -> bool {
        self.app.store.account(self.id).ok().flatten().is_some()
    }

    fn sync(&self, kinds: SyncKinds) {
        if !mail::has_mail(self.app, self.id) {
            // An account without mail (D59): the account sync refreshes its
            // calendar when the refresh is due; this thread's fallback
            // timer is its clock.
            let outcome = block_on(mail::sync_checked(self.app, self.id, false));
            let changed = matches!(&outcome, Ok(r) if r.full || r.stored + r.removed > 0);
            self.tell(outcome.map(|_| ()));
            let calendar = SyncKinds {
                calendar: true,
                ..SyncKinds::default()
            };
            if changed && let Some(event) = pim_event(self.id, calendar) {
                let _ = self.handle.emit(PIM_CHANGED, event);
                crate::due::nudge();
            }
            return;
        }
        if !kinds.mail {
            // Only calendars, contacts or account settings changed: the
            // side steps asked for (and any that are due) alone.
            match block_on(mail::sync_side(self.app, self.id)) {
                Ok(ran) => {
                    let pim = SyncKinds {
                        calendar: ran.calendars,
                        contacts: ran.contacts,
                        ..SyncKinds::default()
                    };
                    if let Some(event) = pim_event(self.id, pim) {
                        let _ = self.handle.emit(PIM_CHANGED, event);
                        crate::due::nudge();
                    }
                    // The UI reads automatic replies and rules again on
                    // `mail-changed`.
                    if ran.identities || ran.auto_replies || ran.rules || ran.templates {
                        let _ = self.handle.emit(MAIL_CHANGED, self.id.0);
                    }
                }
                Err(e) => {
                    crate::logging::warn("push", &format!("account {}: side steps: {e}", self.id.0))
                }
            }
            return;
        }
        // A catch-up or fallback sync, a mail change or the IMAP poll: the
        // mail, and the side steps when due or asked for (card p2-35).
        let outcome = block_on(mail::sync_checked(self.app, self.id, false)).map(|_| ());
        let synced = outcome.is_ok();
        if synced {
            mail::wake_account(self.app, self.id);
        }
        self.tell(outcome);
        // When the account sync ran the calendar and contacts steps, the UI
        // reads `mail-changed` as covering them.
        // Bodies are prefetched by the background thread, which the sync
        // woke (card ux-35, D49).
        let _ = self.handle.emit(MAIL_CHANGED, self.id.0);
    }

    fn stream_open(&self, open: bool) {
        crate::freshness::stream(self.id, open);
    }

    fn signalled(&self, kinds: SyncKinds) {
        crate::side_steps::request(self.id, crate::side_steps::Steps::named_by(kinds));
    }

    fn open(&self) -> Result<Stream, OpenError> {
        block_on(async {
            let backend = match mail::connect_account(self.app, self.id).await {
                Ok(backend) => backend,
                Err(e) if e.transient => return Err(OpenError::Failed),
                Err(e) => {
                    // Push stops until the user acts; say why.
                    self.tell(Err(e.into()));
                    return Err(OpenError::Unavailable);
                }
            };
            let result = backend.open_watch(&self.app.http, now()).await;
            if let Err(OpenError::Refused) = result {
                mail::forget_password(self.app, self.id).await;
                self.tell(Err(mail::Failure::refused()));
            }
            result
        })
    }
}

/// An open push stream.
pub(crate) enum Stream {
    /// JMAP EventSource.
    Events {
        response: reqwest::Response,
        parser: EventStream,
        /// The types asked for, and which sync each change calls for.
        subscription: Subscription,
    },
    /// IMAP IDLE on the inbox, on a connection of its own.
    Idle {
        watch: InboxWatch<
            <crate::connector::TcpConnector as nomailer_backend_imap::StreamConnector>::Stream,
        >,
        /// When the account's mail was last synced because of the poll.
        last_poll: i64,
    },
}

/// Why a stream could not be opened.
pub(crate) enum OpenError {
    /// Push cannot work for now: the server offers no EventSource.
    Unavailable,
    /// The server refused the credentials; push stops until the user acts.
    Refused,
    /// Try again later.
    Failed,
}

fn now() -> i64 {
    SystemClock.now_unix_millis()
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::handle().block_on(future)
}

/// A number in `[0, 1)` from the operating system's random source.
fn jitter() -> f64 {
    getrandom::u32().map_or(0.0, |n| f64::from(n) / (f64::from(u32::MAX) + 1.0))
}

fn until(at: i64) -> Duration {
    Duration::from_millis(u64::try_from(at - now()).unwrap_or(0)).min(MAX_WAIT)
}

/// Runs one account's push stream until the account is removed or the app
/// stops.
pub(crate) fn run(host: &impl Host, signals: &Receiver<Signal>) {
    /// Reports the stream closed however the loop ends, a panic included.
    struct Closed<'a, H: Host>(&'a H);
    impl<H: Host> Drop for Closed<'_, H> {
        fn drop(&mut self) {
            self.0.stream_open(false);
        }
    }
    let _closed = Closed(host);
    run_stream(host, signals);
}

fn run_stream(host: &impl Host, signals: &Receiver<Signal>) {
    let mut scheduler = PushScheduler::new(now());
    let mut stream: Option<Stream> = None;
    let mut told_open = false;
    loop {
        // Opening the account skips its sync while the stream is open.
        if scheduler.is_open() != told_open {
            told_open = scheduler.is_open();
            host.stream_open(told_open);
        }
        loop {
            match signals.try_recv() {
                Ok(Signal::Enable) => scheduler.enable(now()),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if !host.exists() {
            return;
        }
        match scheduler.next(now()) {
            PushAction::Sync => {
                host.signalled(scheduler.signalled());
                host.sync(scheduler.kinds());
                scheduler.synced(now());
            }
            PushAction::Connect => match host.open() {
                Ok(opened) => {
                    stream = Some(opened);
                    scheduler.opened(now());
                }
                Err(OpenError::Unavailable | OpenError::Refused) => {
                    crate::logging::warn(
                        "push",
                        "push stopped: unavailable or credentials refused",
                    );
                    scheduler.disable(now());
                }
                Err(OpenError::Failed) => {
                    crate::logging::info("push", "push stream could not be opened; will retry");
                    scheduler.closed(now(), jitter());
                }
            },
            PushAction::Reconnect => {
                stream = None;
                scheduler.closed(now(), jitter());
            }
            PushAction::WaitUntil(at) => match stream.as_mut() {
                Some(Stream::Events {
                    response,
                    parser,
                    subscription,
                }) => {
                    let wait = until(at);
                    // The timer must be made inside the runtime.
                    let read = async { tokio::time::timeout(wait, response.chunk()).await };
                    match block_on(read) {
                        Ok(Ok(Some(bytes))) => {
                            let kinds = parser
                                .feed(&bytes)
                                .iter()
                                .filter_map(StateChange::parse)
                                .fold(SyncKinds::default(), |kinds, change| {
                                    kinds.union(subscription.kinds(&change))
                                });
                            scheduler.changed_kinds(now(), kinds);
                        }
                        Ok(Ok(None) | Err(_)) => {
                            stream = None;
                            scheduler.closed(now(), jitter());
                        }
                        Err(_elapsed) => {}
                    }
                }
                Some(Stream::Idle { watch, last_poll }) => {
                    let wait = until(at).min(IDLE_SLICE);
                    match block_on(watch.wait(wait)) {
                        Ok(event) => {
                            let t = now();
                            scheduler.heard(t);
                            // Other folders have no IDLE; they are polled.
                            // Either way only mail is named: the side steps
                            // keep their own schedule (card p2-35).
                            if event == WatchEvent::Changed || t - *last_poll >= POLL_MS {
                                *last_poll = t;
                                scheduler.changed_kinds(t, SyncKinds::MAIL);
                            }
                        }
                        Err(_) => {
                            stream = None;
                            scheduler.closed(now(), jitter());
                        }
                    }
                }
                None => match signals.recv_timeout(until(at)) {
                    Ok(Signal::Enable) => scheduler.enable(now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            },
        }
    }
}

/// Opens the push stream of the account `client` is connected to.
pub(crate) async fn open_stream<H: HttpClient>(
    http: &ReqwestHttp,
    client: &JmapClient<H>,
) -> Result<Stream, OpenError> {
    let subscription = Subscription::for_session(client.session());
    let request = client
        .event_source_request(&subscription.types(), PING_SECONDS)
        .ok_or(OpenError::Unavailable)?;
    let response = http
        .open_stream(request)
        .await
        .map_err(|_| OpenError::Failed)?;
    match response.status().as_u16() {
        200..=299 => Ok(Stream::Events {
            response,
            parser: EventStream::new(),
            subscription,
        }),
        401 | 403 => Err(OpenError::Refused),
        _ => Err(OpenError::Failed),
    }
}

#[cfg(test)]
mod tests {
    use nomailer_core::backend::mail::ErrorKind;

    use super::*;

    #[test]
    fn failures_are_told_and_the_first_success_after_one() {
        let id = AccountId(4);
        let refused = mail::Failure::refused();
        let event = sync_event(id, false, Err(refused.clone())).unwrap();
        assert_eq!(event.account_id, 4);
        assert_eq!(event.error, Some(refused.clone().into()));
        assert_eq!(refused.kind, ErrorKind::Auth);
        assert!(sync_event(id, true, Err(refused)).is_some());
        let cleared = sync_event(id, true, Ok(())).unwrap();
        assert_eq!(cleared.error, None);
        assert!(sync_event(id, false, Ok(())).is_none());
    }

    #[test]
    fn calendars_and_contacts_are_told_only_when_synced() {
        let id = AccountId(3);
        let mail = SyncKinds {
            mail: true,
            ..SyncKinds::default()
        };
        assert_eq!(pim_event(id, mail), None);
        let contacts = SyncKinds {
            contacts: true,
            ..SyncKinds::default()
        };
        let json = serde_json::to_value(pim_event(id, contacts).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"accountId": 3, "calendar": false, "contacts": true})
        );
        let all = pim_event(id, SyncKinds::ALL).unwrap();
        assert!(all.calendar && all.contacts);
    }

    #[test]
    fn the_event_has_the_bridge_shape() {
        let event = sync_event(AccountId(2), false, Err(mail::Failure::refused())).unwrap();
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["accountId"], 2);
        assert_eq!(json["error"]["kind"], "auth");
        assert!(
            json["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with(nomailer_core::queue::AUTH_REFUSED)
        );
        let cleared =
            serde_json::to_value(sync_event(AccountId(2), true, Ok(())).unwrap()).unwrap();
        assert!(cleared["error"].is_null());
    }
}
