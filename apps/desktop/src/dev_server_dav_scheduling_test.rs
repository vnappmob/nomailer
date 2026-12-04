//! Meeting invitations from a CalDAV account (card p5-15, slice 4) against
//! the JMAP test server's DAV side, with two test accounts: the first
//! organizes, the second is the only attendee. Through the shell's real
//! HTTP client and DNS, the DAV backend, the core's queues and in-memory
//! SQLite stores. Ignored by default; needs `NOMAILER_DEV_URL`, the first
//! account in `NOMAILER_DEV_USER`/`NOMAILER_DEV_PASSWORD` and the second in
//! `NOMAILER_DEV_USER2`/`NOMAILER_DEV_PASSWORD2`.
//!
//! 1. Server scheduling (RFC 6638): a tagged meeting saved with Send
//!    reaches the attendee; the attendee accepts in its own CalDAV
//!    calendar through the queue and the server sends the one REPLY (the
//!    app queues no mail); an edit saved without sending sends
//!    nothing; a moved time saved with Send sends an update; deleting with
//!    Send sends a cancellation.
//! 2. iMIP through the paired mail account: the same account treated as a
//!    server without scheduling; the invitation, update and cancellation
//!    are queued as mail and each reaches the attendee exactly once, the
//!    server sending nothing of its own.
//!
//! Mail goes only between the two test accounts. Prints booleans, counts
//! and timings only; deletes the events, the messages and the tagged items
//! of both schedule inboxes, also after a failed step.

use std::time::{Duration, Instant};

use nomailer_backend_dav::request::{self, Auth, Req};
use nomailer_backend_dav::url::Url;
use nomailer_backend_dav::xml::{self, CALDAV, DAV};
use nomailer_backend_dav::{DavAccount, DavAddress, Scheduling};
use nomailer_core::backend::mail::{MailBackend, RemoteEmailId};
use nomailer_core::backend::pim::{PimBackend, PimKind};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::edit::{self, Choice, EventChanges};
use nomailer_core::pim::event::ParticipationStatus;
use nomailer_core::pim::schedule::{self, AttendeeInput};
use nomailer_core::pim::sync::sync_kind;
use nomailer_core::pim::{CollectionId, ObjectId, PimStore, itip, ops};
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

use crate::dev_server_invitations_test::{catching, method};
use crate::dev_server_send_test::{Env, setup_as};
use crate::dns::SystemDns;
use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', ':']).next().unwrap_or("").to_owned()
}

/// How long to wait before concluding that nothing more arrives.
const QUIET: Duration = Duration::from_secs(10);

/// One side: its mail account (JMAP) and its CalDAV account in one store.
struct Side {
    mail: Env,
    http: ReqwestHttp,
    dav: DavAddress,
    user: String,
    password: String,
    account: AccountId,
}

impl Side {
    async fn open(user_var: &str, password_var: &str) -> Self {
        let (user, password) = (var(user_var), var(password_var));
        let mail = setup_as(
            SqliteStore::open_in_memory().unwrap(),
            user_var,
            password_var,
        )
        .await;
        let http = ReqwestHttp::new().unwrap();
        // Errors are shown by kind only: their text may name the server.
        let found = nomailer_backend_dav::find(
            &http,
            &SystemDns::new(),
            &mail.me,
            Some(&host_of(&var("NOMAILER_DEV_URL"))),
        )
        .await
        .unwrap_or_else(|e| panic!("discovery: {:?}", e.kind()));
        let dav = nomailer_backend_dav::sign_in(&http, &found, &mail.me, &user, &password)
            .await
            .unwrap_or_else(|e| panic!("sign-in: {:?}", e.kind()));
        let account = mail
            .store
            .create_account(&NewAccount {
                name: "Calendars".into(),
                session_url: dav.session_url(),
                username: user.clone(),
            })
            .unwrap();
        Self {
            mail,
            http,
            dav,
            user,
            password,
            account,
        }
    }

    fn backend(&self, scheduling: &Scheduling) -> DavAccount<ReqwestHttp> {
        let mut dav = self.dav.clone();
        dav.scheduling = scheduling.clone();
        DavAccount::new(
            self.http.clone(),
            dav,
            &self.user,
            &self.password,
            SystemClock.now_unix_millis(),
        )
    }

    fn store(&self) -> &SqliteStore {
        &self.mail.store
    }

    async fn sync(&self) {
        let mut backend = self.backend(&self.dav.scheduling);
        sync_kind(&mut backend, self.store(), self.account, PimKind::Calendar)
            .await
            .unwrap_or_else(|e| panic!("dav sync: {:?}", e.kind()));
    }

    fn calendar(&self) -> CollectionId {
        self.store()
            .collections(self.account, PimKind::Calendar)
            .unwrap()
            .into_iter()
            .find(|c| c.is_default && c.may_write)
            .or_else(|| {
                self.store()
                    .collections(self.account, PimKind::Calendar)
                    .unwrap()
                    .into_iter()
                    .find(|c| c.may_write)
            })
            .expect("no writable calendar over DAV")
            .id
    }

    /// Runs the calendar queue once; the one queued write must succeed.
    async fn run_dav(&self, scheduling: &Scheduling, step: &str) {
        let started = Instant::now();
        let mut backend = self.backend(scheduling);
        let r = ops::run_due(&mut backend, self.store(), &SystemClock, self.account)
            .await
            .unwrap_or_else(|e| panic!("{step}: queue: {e:?}"));
        println!(
            "{step}: calendar write done={} failed={} in {:?}",
            r.done,
            r.failed,
            started.elapsed()
        );
        if (r.done, r.failed, r.deferred) != (1, 0, 0) {
            // The stored error text names no server, address or content.
            let errors: Vec<String> = self
                .store()
                .operations(self.account)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|o| o.last_error)
                .collect();
            panic!("{step}: the calendar write did not succeed: {errors:?}");
        }
    }

    /// Runs the mail queue once and returns how many messages it sent.
    async fn run_mail(&mut self) -> usize {
        let r = queue::run_due(
            &mut self.mail.backend,
            &self.mail.store,
            &SystemClock,
            self.mail.account,
        )
        .await
        .unwrap();
        assert_eq!((r.failed, r.deferred), (0, 0), "a message was not sent");
        r.done
    }

    /// This side's delivered messages whose subject contains `needle`:
    /// (id, subject).
    async fn messages(&self, needle: &str) -> Vec<(String, String)> {
        let client = self.mail.backend.client();
        let account = client.session().account_id.clone();
        let results = client
            .call(&[
                (
                    "Email/query",
                    json!({ "accountId": account, "filter": { "subject": needle } }),
                ),
                (
                    "Email/get",
                    json!({
                        "accountId": account,
                        "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                        "properties": ["subject", "keywords"],
                    }),
                ),
            ])
            .await
            .unwrap();
        results[1].as_ref().unwrap()["list"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["keywords"].get("$draft").is_none())
            .map(|e| {
                (
                    e["id"].as_str().unwrap().to_owned(),
                    e["subject"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    fn count(list: &[(String, String)], prefix: &str) -> usize {
        list.iter().filter(|(_, s)| s.starts_with(prefix)).count()
    }

    /// Waits for `n` messages whose subject starts with `prefix` and
    /// contains `needle`; returns the raw form of one, and the time taken.
    async fn arrived(&mut self, needle: &str, prefix: &str, n: usize) -> (Vec<u8>, Duration) {
        let started = Instant::now();
        for _ in 0..45 {
            let list = self.messages(needle).await;
            if Self::count(&list, prefix) >= n {
                let id = list
                    .into_iter()
                    .rev()
                    .find(|(_, s)| s.starts_with(prefix))
                    .unwrap()
                    .0;
                let raw = self
                    .mail
                    .backend
                    .fetch_raw(&RemoteEmailId(id))
                    .await
                    .unwrap();
                return (raw, started.elapsed());
            }
            SystemClock.sleep(Duration::from_secs(1)).await;
        }
        panic!("no message starting with {prefix:?} arrived");
    }

    /// The title of the copy of `uid` in this side's calendars over JMAP.
    async fn copy_title(&mut self, uid: &str) -> Option<String> {
        let id = self
            .mail
            .backend
            .find_object(PimKind::Calendar, uid)
            .await
            .ok()
            .flatten()?;
        let found = self
            .mail
            .backend
            .get_objects(PimKind::Calendar, &[id])
            .await
            .ok()?;
        found.into_iter().next().and_then(|o| {
            o.body
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
    }

    async fn wait_copy(&mut self, uid: &str, title: impl Fn(&str) -> bool) -> Option<Duration> {
        let started = Instant::now();
        for _ in 0..45 {
            if self.copy_title(uid).await.is_some_and(|t| title(&t)) {
                return Some(started.elapsed());
            }
            SystemClock.sleep(Duration::from_secs(1)).await;
        }
        None
    }

    /// Removes the events with these UIDs over JMAP, without messages.
    async fn remove_events(&mut self, uids: &[String]) {
        for uid in uids {
            if let Ok(Some(remote)) = self.mail.backend.find_object(PimKind::Calendar, uid).await {
                let _ = self
                    .mail
                    .backend
                    .destroy_object(PimKind::Calendar, &remote, false)
                    .await;
            }
        }
    }

    /// Deletes the items of the schedule inbox (RFC 6638) that mention
    /// `tag`; returns how many.
    async fn clear_schedule_inbox(&self, tag: &str) -> Result<usize, String> {
        let home = self.dav.cal.clone().ok_or("no calendar home")?;
        let auth = Auth::basic(&self.user, &self.password, home.clone());
        let principal = self
            .href_prop(
                &auth,
                home,
                "d:current-user-principal",
                DAV,
                "current-user-principal",
            )
            .await?;
        let inbox = self
            .href_prop(
                &auth,
                principal,
                "c:schedule-inbox-URL",
                CALDAV,
                "schedule-inbox-URL",
            )
            .await?;
        let got = self
            .dav_send(
                &auth,
                "PROPFIND",
                inbox.clone(),
                Some("1"),
                xml::propfind(&["d:getetag"]),
            )
            .await?;
        let list = xml::multistatus(&got.1).map_err(|_| "inbox: not a multistatus")?;
        let mut removed = 0;
        for r in list.responses {
            let item = inbox.join(&r.href).map_err(|_| "inbox: bad href")?;
            if item.path() == inbox.path()
                || item.path().trim_end_matches('/') == inbox.path().trim_end_matches('/')
            {
                continue;
            }
            let body = self
                .dav_send(&auth, "GET", item.clone(), None, String::new())
                .await?
                .1;
            if String::from_utf8_lossy(&body).contains(tag) {
                let status = self
                    .dav_send(&auth, "DELETE", item, None, String::new())
                    .await?
                    .0;
                if (200..300).contains(&status) {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    async fn href_prop(
        &self,
        auth: &Auth,
        url: Url,
        prop: &str,
        ns: &str,
        name: &str,
    ) -> Result<Url, String> {
        let got = self
            .dav_send(
                auth,
                "PROPFIND",
                url.clone(),
                Some("0"),
                xml::propfind(&[prop]),
            )
            .await?;
        let list = xml::multistatus(&got.1).map_err(|_| format!("{name}: not a multistatus"))?;
        let href = list
            .responses
            .iter()
            .find_map(|r| r.prop(ns, name).and_then(|p| p.hrefs().into_iter().next()))
            .ok_or_else(|| format!("{name}: not offered"))?;
        url.join(&href).map_err(|_| format!("{name}: bad href"))
    }

    async fn dav_send(
        &self,
        auth: &Auth,
        method: &str,
        url: Url,
        depth: Option<&str>,
        body: String,
    ) -> Result<(u16, Vec<u8>), String> {
        let got = request::send(
            &self.http,
            Req {
                method,
                url,
                depth,
                body,
                auth: Some(auth),
                max_body: 4 * 1024 * 1024,
                content_type: None,
                headers: Vec::new(),
            },
        )
        .await
        .map_err(|e| format!("{method}: {:?}", e.kind()))?;
        Ok((got.response.status, got.response.body))
    }
}

fn meeting(title: &str, organizer: &str, guest: &str) -> Map<String, Value> {
    let changes = EventChanges {
        title: title.into(),
        description: None,
        location: None,
        start: "2027-03-15T10:00:00".into(),
        end: "2027-03-15T11:00:00".into(),
        time_zone: Some("Europe/Berlin".into()),
        all_day: false,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: None,
        private: None,
    };
    schedule::with_attendees(
        &edit::new_event(&changes).unwrap(),
        &[AttendeeInput {
            email: guest.into(),
            name: Some("Guest".into()),
            kind: None,
        }],
        &AttendeeInput {
            email: organizer.into(),
            name: None,
            kind: None,
        },
    )
}

fn effective(side: &Side, id: ObjectId) -> Map<String, Value> {
    side.store().object(id).unwrap().unwrap().effective()
}

/// Part 1: the server sends the scheduling messages.
async fn server_scheduling(org: &mut Side, guest: &mut Side, uids: &mut Vec<String>) {
    let tag = org.mail.tag.clone();
    let needle = format!("{tag} server");
    let sched = org.dav.scheduling.clone();
    let caps = org
        .backend(&sched)
        .pim_capabilities(PimKind::Calendar)
        .unwrap();
    println!(
        "server: scheduling found={} server_scheduling={} imip_scheduling={}",
        matches!(sched, Scheduling::Server(_)),
        caps.server_scheduling,
        caps.imip_scheduling
    );
    assert!(caps.server_scheduling && !caps.imip_scheduling);

    // Invitation: saved with Send.
    let title = format!("nomailer test {needle} meeting");
    let body = meeting(&title, &org.mail.me, &guest.mail.me);
    let calendar = org.calendar();
    let id = ops::create_object_notify(
        org.store(),
        &OsRandom,
        &SystemClock,
        org.account,
        PimKind::Calendar,
        &[calendar],
        body,
        true,
    )
    .unwrap();
    let uid = org.store().object(id).unwrap().unwrap().uid;
    uids.push(uid.clone());
    org.run_dav(&sched, "server: invitation").await;
    let (raw, took) = guest.arrived(&needle, "Invitation", 1).await;
    let copy = guest.wait_copy(&uid, |_| true).await;
    println!(
        "server: invitation arrived in {took:?} method={} copy in the attendee's calendar={}",
        method(&raw),
        copy.is_some()
    );
    assert_eq!(method(&raw), "REQUEST");
    assert!(copy.is_some());
    assert_eq!(org.run_mail().await, 0, "the organizer queued mail");

    // The attendee accepts in its CalDAV calendar, as Accept in the event
    // does: the stored participation changes through the queue, and the
    // server sends the reply (no iMIP reply is queued).
    guest.sync().await;
    let guest_sched = guest.dav.scheduling.clone();
    let replies_by_server = guest
        .backend(&guest_sched)
        .pim_capabilities(PimKind::Calendar)
        .unwrap()
        .server_replies;
    assert!(replies_by_server);
    let theirs = guest
        .store()
        .objects_by_uid(guest.account, PimKind::Calendar, std::slice::from_ref(&uid))
        .unwrap()
        .into_iter()
        .next()
        .expect("the invitation is not in the attendee's store");
    let series = theirs.effective();
    let me = [guest.mail.me.clone()];
    let key = edit::my_participant(&series, &me).expect("the attendee is not listed");
    let accepted = edit::with_participation(&series, &key, &ParticipationStatus::Accepted).unwrap();
    ops::edit_object(guest.store(), &SystemClock, theirs.id, accepted).unwrap();
    guest.run_dav(&guest_sched, "server: answer saved").await;
    assert_eq!(guest.run_mail().await, 0, "the attendee queued mail");
    let (raw, took) = org.arrived(&needle, "Accepted", 1).await;
    SystemClock.sleep(QUIET).await;
    let replies = Side::count(&org.messages(&needle).await, "Accepted");
    org.sync().await;
    let status = effective(org, id)["participants"]
        .as_object()
        .map(|p| {
            p.values()
                .filter(|v| v["participationStatus"] == "accepted")
                .count()
        })
        .unwrap_or(0);
    println!(
        "server: reply arrived in {took:?} method={} replies at the organizer={replies} accepted participants in the organizer's copy={status}",
        method(&raw)
    );
    assert_eq!(method(&raw), "REPLY");
    assert_eq!(replies, 1);

    // Saved without sending: nothing reaches the attendee.
    let mut quiet = effective(org, id);
    quiet.insert("title".into(), json!(format!("{title} quiet")));
    ops::edit_object_notify(org.store(), &SystemClock, id, quiet, false).unwrap();
    org.run_dav(&sched, "server: saved without sending").await;
    SystemClock.sleep(QUIET).await;
    let updates = Side::count(&guest.messages(&needle).await, "Updated invitation");
    let unchanged = guest
        .copy_title(&uid)
        .await
        .is_some_and(|t| !t.ends_with("quiet"));
    println!("server: without sending: updates={updates} attendee's copy unchanged={unchanged}");
    assert_eq!(updates, 0);
    assert!(unchanged);

    // A new time, saved with Send.
    let moved = edit::shift(&effective(org, id), 3600);
    ops::edit_object_notify(org.store(), &SystemClock, id, moved, true).unwrap();
    org.run_dav(&sched, "server: update").await;
    let (raw, took) = guest.arrived(&needle, "Updated invitation", 1).await;
    let follows = guest.wait_copy(&uid, |t| t.ends_with("quiet")).await;
    println!(
        "server: update arrived in {took:?} method={} attendee's copy has the earlier edit={}",
        method(&raw),
        follows.is_some()
    );
    assert_eq!(method(&raw), "REQUEST");

    // Deleted with Send.
    ops::delete_object_notify(org.store(), &SystemClock, id, true).unwrap();
    org.run_dav(&sched, "server: cancellation").await;
    let (raw, took) = guest.arrived(&needle, "Cancel", 1).await;
    println!(
        "server: cancellation arrived in {took:?} method={}",
        method(&raw)
    );
    assert_eq!(method(&raw), "CANCEL");
    assert_eq!(org.run_mail().await, 0, "the organizer queued mail");
}

/// Part 2: the server sends nothing; the mail account sends iMIP.
async fn by_mail(org: &mut Side, guest: &mut Side, uids: &mut Vec<String>) {
    let tag = org.mail.tag.clone();
    let needle = format!("{tag} imip");
    let none = Scheduling::None;
    let caps = org
        .backend(&none)
        .pim_capabilities(PimKind::Calendar)
        .unwrap();
    println!(
        "imip: server_scheduling={} imip_scheduling={}",
        caps.server_scheduling, caps.imip_scheduling
    );
    assert!(!caps.server_scheduling && caps.imip_scheduling);

    // Invitation.
    let title = format!("nomailer test {needle} meeting");
    let body = itip::next_sequence(None, &meeting(&title, &org.mail.me, &guest.mail.me));
    let calendar = org.calendar();
    let id = ops::create_object_notify(
        org.store(),
        &OsRandom,
        &SystemClock,
        org.account,
        PimKind::Calendar,
        &[calendar],
        body,
        true,
    )
    .unwrap();
    let uid = org.store().object(id).unwrap().unwrap().uid;
    uids.push(uid.clone());
    let after = effective(org, id);
    let drafts = itip::queue_organizer(
        org.store(),
        &OsRandom,
        &SystemClock,
        org.mail.account,
        None,
        Some(&after),
    )
    .unwrap();
    org.run_dav(&none, "imip: invitation saved").await;
    assert_eq!(org.run_mail().await, drafts.len());
    let (raw, took) = guest.arrived(&needle, "Invitation", 1).await;
    SystemClock.sleep(QUIET).await;
    let invitations = Side::count(&guest.messages(&needle).await, "Invitation");
    let copy = guest.copy_title(&uid).await.is_some();
    println!(
        "imip: messages queued={} invitation arrived in {took:?} method={} invitations received={invitations} copy placed by the server={copy}",
        drafts.len(),
        method(&raw)
    );
    assert_eq!(method(&raw), "REQUEST");
    assert_eq!(invitations, 1, "the server sent an invitation of its own");

    // Update, with the next sequence.
    let before = effective(org, id);
    let moved = itip::next_sequence(Some(&before), &edit::shift(&before, 3600));
    ops::edit_object_notify(org.store(), &SystemClock, id, moved, true).unwrap();
    let after = effective(org, id);
    itip::queue_organizer(
        org.store(),
        &OsRandom,
        &SystemClock,
        org.mail.account,
        Some(&before),
        Some(&after),
    )
    .unwrap();
    org.run_dav(&none, "imip: update saved").await;
    assert_eq!(org.run_mail().await, 1);
    let (raw, took) = guest.arrived(&needle, "Updated invitation", 1).await;
    let sequence: Vec<String> = nomailer_core::pim::invite::calendar_parts(&raw)
        .iter()
        .flat_map(|p| {
            String::from_utf8_lossy(p)
                .lines()
                .filter_map(|l| l.trim().strip_prefix("SEQUENCE:").map(str::to_owned))
                .collect::<Vec<_>>()
        })
        .collect();
    SystemClock.sleep(QUIET).await;
    let updates = Side::count(&guest.messages(&needle).await, "Updated invitation");
    println!(
        "imip: update arrived in {took:?} method={} sequence={sequence:?} updates received={updates}",
        method(&raw)
    );
    assert_eq!(method(&raw), "REQUEST");
    assert_eq!(updates, 1, "the server sent an update of its own");
    assert_eq!(sequence, ["1"]);

    // Cancellation.
    let before = effective(org, id);
    ops::delete_object_notify(org.store(), &SystemClock, id, true).unwrap();
    itip::queue_organizer(
        org.store(),
        &OsRandom,
        &SystemClock,
        org.mail.account,
        Some(&before),
        None,
    )
    .unwrap();
    org.run_dav(&none, "imip: deleted").await;
    assert_eq!(org.run_mail().await, 1);
    let (raw, took) = guest.arrived(&needle, "Cancelled", 1).await;
    SystemClock.sleep(QUIET).await;
    let cancels = Side::count(&guest.messages(&needle).await, "Cancelled");
    println!(
        "imip: cancellation arrived in {took:?} method={} cancellations received={cancels}",
        method(&raw)
    );
    assert_eq!(method(&raw), "CANCEL");
    assert_eq!(cancels, 1, "the server sent a cancellation of its own");
}

#[test]
#[ignore = "needs a JMAP test server with two test accounts"]
fn dev_server_dav_scheduling() {
    tauri::async_runtime::block_on(async {
        let mut org = Side::open("NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD").await;
        let mut guest = Side::open("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2").await;
        guest.mail.tag = org.mail.tag.clone();
        org.sync().await;
        let mut uids = Vec::new();
        let outcome = catching(async {
            server_scheduling(&mut org, &mut guest, &mut uids).await;
            by_mail(&mut org, &mut guest, &mut uids).await;
        })
        .await;

        // Clean up whatever happened: events, schedule inbox items, mail.
        let tag = org.mail.tag.clone();
        org.remove_events(&uids).await;
        guest.remove_events(&uids).await;
        for (name, side) in [("organizer", &org), ("attendee", &guest)] {
            match side.clear_schedule_inbox(&tag).await {
                Ok(n) => println!("{name}: schedule inbox items removed={n}"),
                Err(e) => println!("{name}: schedule inbox not cleared: {e}"),
            }
        }
        org.mail.cleanup().await;
        guest.mail.cleanup().await;
        let mut left = 0;
        for uid in &uids {
            left += usize::from(org.copy_title(uid).await.is_some());
            left += usize::from(guest.copy_title(uid).await.is_some());
        }
        let mail_left = org.messages(&tag).await.len() + guest.messages(&tag).await.len();
        println!("left after clean-up: events={left} messages={mail_left}");
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}
