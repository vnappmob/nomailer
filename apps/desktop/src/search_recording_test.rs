//! The app behind the website's search recording (card rel-10): serves the
//! built UI (`ui/dist`) to a headless browser on the loopback interface and
//! answers its calls with the shell's own commands, the core and a SQLite
//! store holding 50,000 synthetic English messages. Nothing is scripted: what
//! the page shows is what the store returned for the text typed so far. Only
//! the transport differs from the app (HTTP instead of Tauri's IPC).
//!
//! Started by `scripts/record-search.mjs`; ignored by default. Run in a
//! release build, as the app is shipped:
//! `NOMAILER_RECORD_DIR=<dir> NOMAILER_RECORD_PORT=<port> cargo test --release
//! -p nomailer-desktop --bin nomailer-desktop -- --ignored --nocapture --exact
//! search_recording_test::serve_search_recording`.
//! It stops when its standard input closes. No network beyond the loopback
//! interface, no Keychain, no window.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

use nomailer_core::backend::mail::{
    EmailAddress, EmailSummary, Keyword, MailboxRole, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::message;
use nomailer_core::model::NewAccount;
use nomailer_core::shell::Clock;
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};

use crate::config::{self, Settings};
use crate::mail::App;
use crate::platform::SystemClock;
use crate::secrets::{CachedSecrets, Keychain};
use crate::{calendar, categories, commands, contacts, reminders, search, templates, tray};

const TOTAL: usize = 50_000;
/// Messages whose text is stored and searched too: the newest three months,
/// the app's default window, which the results say was searched.
const BODIES: usize = 9_000;

/// A fixed sequence, so every run makes the same mailbox (xorshift).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.roll(of.len())]
    }
}

const PEOPLE: [&str; 16] = [
    "Avery Example",
    "Blake Example",
    "Casey Sample",
    "Jordan Sample",
    "Robin Example",
    "Sam Example",
    "Morgan Sample",
    "Riley Example",
    "Quinn Sample",
    "Taylor Example",
    "Drew Sample",
    "Jamie Example",
    "Harper Sample",
    "Rowan Example",
    "Facilities Team",
    "Accounts Payable",
];
const THINGS: [&str; 12] = [
    "the office chairs",
    "the brochures",
    "the spring event",
    "the new laptops",
    "the warehouse racks",
    "the catering",
    "the meeting room",
    "the delivery vans",
    "the training day",
    "the trade show stand",
    "the printer paper",
    "the garden work",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Subject, preview and attachment of one made-up message; `{n}`, `{t}` and
/// `{m}` stand for a number, a thing and a month.
const INVOICES: [(&str, &str, bool); 8] = [
    (
        "Invoice {n} for {t}",
        "The invoice is attached, payment is due at the end of {m}.",
        true,
    ),
    (
        "Re: Invoice {n}",
        "Thank you, the invoice was paid this morning.",
        false,
    ),
    (
        "Question about invoice {n}",
        "The invoice shows two deliveries, we only received one.",
        false,
    ),
    (
        "Corrected invoice for {m}",
        "This invoice replaces the one we sent last week.",
        true,
    ),
    (
        "Paid: invoice {n}",
        "Your payment for {t} has arrived, thank you.",
        false,
    ),
    (
        "Invoices from the print shop",
        "Two invoices for {t}, both approved.",
        true,
    ),
    (
        "Reminder: invoice {n}",
        "Payment for {t} was due on Friday.",
        true,
    ),
    (
        "Invoice address",
        "Please send every invoice to the new address from {m}.",
        false,
    ),
];
const OTHERS: [(&str, &str, bool); 26] = [
    (
        "Quarterly planning notes",
        "The agenda for next week's session is attached.",
        true,
    ),
    (
        "Invitation: supplier day",
        "Doors open at nine, please reply by Friday.",
        false,
    ),
    (
        "Inventory count on Monday",
        "We start with the ground floor at eight.",
        false,
    ),
    (
        "Inventory for {m}",
        "The list is ready, nothing is missing.",
        true,
    ),
    (
        "Interview schedule",
        "Three candidates, one hour each.",
        false,
    ),
    (
        "Insurance renewal",
        "The new policy starts at the end of {m}.",
        true,
    ),
    (
        "Introducing the new team",
        "Three people join us this month.",
        false,
    ),
    (
        "Internet outage on Tuesday",
        "The line will be down from six to seven.",
        false,
    ),
    (
        "Instructions for {t}",
        "One page, with the phone numbers at the bottom.",
        true,
    ),
    (
        "Lunch at the café on Friday",
        "Shall we meet at noon?",
        false,
    ),
    (
        "Customer survey questions",
        "I trimmed the list to twelve questions.",
        false,
    ),
    (
        "Contract draft for {t}",
        "Changes are marked, can you review by Thursday?",
        true,
    ),
    (
        "Order {n} has shipped",
        "The parcel should arrive on Wednesday.",
        false,
    ),
    (
        "Photos of {t}",
        "A few of the best ones, the rest are on the shared drive.",
        true,
    ),
    (
        "Agenda for the {m} review",
        "Please add your topics before Thursday.",
        false,
    ),
    (
        "Travel plans for {m}",
        "The train leaves at ten past eight.",
        false,
    ),
    (
        "New prices from {m}",
        "The updated price list is attached.",
        true,
    ),
    (
        "Parking on Monday",
        "The lower level stays closed until noon.",
        false,
    ),
    (
        "Notes from the call",
        "Three open points, all of them small.",
        false,
    ),
    ("Budget for {t}", "We have room for one more quote.", false),
    ("Office closed on Friday", "Back on Monday as usual.", false),
    ("Build report {n}", "All checks passed.", false),
    ("Meeting moved to three", "Same room, same people.", false),
    ("Your desk key", "Collect the key at the front desk.", false),
    ("Quote {n} for {t}", "Valid until the end of {m}.", true),
    (
        "Thank you for {t}",
        "Everyone was happy with the result.",
        false,
    ),
];

/// Message `i` of the mailbox, the newest first, `now` in Unix seconds.
fn email(i: usize, now: i64, dice: &mut Dice, recent: &mut Vec<&'static str>) -> EmailSummary {
    let templates: &[(&'static str, &str, bool)] = if dice.roll(100) < 24 {
        &INVOICES
    } else {
        &OTHERS
    };
    // No subject twice within a few rows.
    let (subject, preview, has_attachment) = loop {
        let picked = templates[dice.roll(templates.len())];
        if !recent.contains(&picked.0) {
            break picked;
        }
    };
    recent.push(subject);
    if recent.len() > 6 {
        recent.remove(0);
    }
    let (number, thing, month) = (
        (18_400 - i / 3).to_string(),
        dice.pick(&THINGS),
        dice.pick(&MONTHS),
    );
    let fill = |text: &str| {
        text.replace("{n}", &number)
            .replace("{t}", thing)
            .replace("{m}", month)
    };
    let sender = dice.pick(&PEOPLE);
    let address = format!(
        "{}@example.test",
        sender.split(' ').next().unwrap().to_lowercase()
    );
    let mut keywords = BTreeSet::new();
    if i > 3 && dice.roll(8) != 0 {
        keywords.insert(Keyword::new(Keyword::SEEN));
    }
    if dice.roll(40) == 0 {
        keywords.insert(Keyword::new(Keyword::FLAGGED));
    }
    // 60% in the Inbox, the rest over four folders, as in the benchmark.
    let folder = if i < 20 || i % 10 < 6 { 0 } else { 1 + i % 4 };
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(format!("e{i}")),
        mailboxes: [RemoteMailboxId(FOLDERS[folder].0.into())]
            .into_iter()
            .collect(),
        message_id: Some(format!("m{i}@example.test")),
        thread_id: Some(format!("t{i}")),
        references: Vec::new(),
        subject: Some(fill(subject)),
        from: vec![EmailAddress {
            name: Some(sender.into()),
            email: address,
        }],
        to: Vec::new(),
        // Between 5 and 26 minutes apart: about eighteen months of mail.
        received_at: Some(now - 420 - i as i64 * 930 - dice.roll(600) as i64),
        keywords,
        size: 2_000 + dice.roll(36_000) as u64,
        preview: Some(fill(preview)),
        has_attachment,
    }
}

/// Folder ids, names and roles.
const FOLDERS: [(&str, &str, Option<MailboxRole>); 5] = [
    ("inbox", "Inbox", Some(MailboxRole::Inbox)),
    ("archive", "Archive", Some(MailboxRole::Archive)),
    ("sent", "Sent", Some(MailboxRole::Sent)),
    ("projects", "Projects", None),
    ("suppliers", "Suppliers", None),
];

fn fill(store: &SqliteStore) {
    let account = store
        .create_account(&NewAccount {
            name: "pilot@example.test".into(),
            session_url: "http://127.0.0.1:9/.well-known/jmap".into(),
            username: "pilot@example.test".into(),
        })
        .unwrap();
    let boxes = FOLDERS.map(|(id, name, role)| RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    });
    store.replace_mailboxes(account, &boxes).unwrap();
    let now = SystemClock.now_unix_millis() / 1000;
    let mut dice = Dice(0x6e6f_6d61_696c_6572);
    let mut recent = Vec::new();
    let emails: Vec<EmailSummary> = (0..TOTAL)
        .map(|i| email(i, now, &mut dice, &mut recent))
        .collect();
    for chunk in emails.chunks(500) {
        store.upsert_emails(account, chunk).unwrap();
    }
    for e in &emails[..BODIES] {
        let id = store.email_by_remote(account, &e.id).unwrap().unwrap();
        let (subject, preview) = (e.subject.as_deref().unwrap(), e.preview.as_deref().unwrap());
        let raw = format!(
            "From: {} <{}>\r\nTo: pilot@example.test\r\nSubject: =?utf-8?Q?{}?=\r\n\
             MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
             Hello,\r\n\r\n{preview}\r\n\r\nBest regards\r\n",
            e.from[0].name.as_deref().unwrap(),
            e.from[0].email,
            subject.replace(' ', "_").replace('é', "=C3=A9"),
        )
        .into_bytes();
        store.set_raw_body(id, &raw, 0).unwrap();
        store
            .set_body_text(id, &message::search_text(&raw))
            .unwrap();
    }
    store.recount_mailboxes(account).unwrap();
    // Everything is downloaded, as after the first full sync.
    for m in store.mailboxes(account).unwrap() {
        store.set_mailbox_listing(m.id, None, true).unwrap();
        store.set_mailbox_backfill(m.id, None, true).unwrap();
    }
    store.set_mail_state(account, Some("0")).unwrap();
}

/// One request: its first line and its body.
fn request(reader: &mut BufReader<TcpStream>) -> Option<(String, Vec<u8>)> {
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some((first, body))
}

/// A file of the built UI.
fn file(dist: &Path, path: &str) -> (u16, &'static str, Vec<u8>) {
    let name = path.split('?').next().unwrap().trim_start_matches('/');
    let name = if name.is_empty() { "index.html" } else { name };
    let kind = match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    match std::fs::read(dist.join(name)) {
        Ok(bytes) if !name.contains("..") => (200, kind, bytes),
        _ => (404, "text/plain", Vec::new()),
    }
}

/// Runs one command of the shell as the page's call and says how long it took.
fn call(
    window: &tauri::WebviewWindow<MockRuntime>,
    command: &str,
    args: serde_json::Value,
) -> (u16, Vec<u8>, f64) {
    let started = Instant::now();
    let answer = get_ipc_response(
        window,
        tauri::webview::InvokeRequest {
            cmd: command.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    );
    let took = started.elapsed().as_secs_f64() * 1000.0;
    match answer {
        Ok(tauri::ipc::InvokeResponseBody::Json(json)) => (200, json.into_bytes(), took),
        Ok(tauri::ipc::InvokeResponseBody::Raw(raw)) => (200, raw, took),
        Err(e) => (400, e.to_string().into_bytes(), took),
    }
}

fn serve(stream: TcpStream, window: &tauri::WebviewWindow<MockRuntime>, dist: &Path) {
    stream.set_nodelay(true).unwrap();
    let mut out = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    while let Some((first, body)) = request(&mut reader) {
        let path = first.split(' ').nth(1).unwrap_or("/");
        let (status, kind, bytes, took) = match path.strip_prefix("/ipc/") {
            Some(command) => {
                let args = serde_json::from_slice(&body).unwrap_or_default();
                let (status, bytes, took) = call(window, command, args);
                (status, "application/json", bytes, took)
            }
            None => {
                let (status, kind, bytes) = file(dist, path);
                (status, kind, bytes, 0.0)
            }
        };
        let head = format!(
            "HTTP/1.1 {status} -\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nx-took-ms: {took:.2}\r\n\r\n",
            bytes.len()
        );
        if out.write_all(&[head.as_bytes(), &bytes].concat()).is_err() {
            return;
        }
    }
}

#[test]
#[ignore = "serves the app for scripts/record-search.mjs"]
fn serve_search_recording() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let dir = PathBuf::from(var("NOMAILER_RECORD_DIR"));
    let port: u16 = var("NOMAILER_RECORD_PORT").parse().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let store = SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap();
    if store.accounts().unwrap().is_empty() {
        fill(&store);
    }
    let account = store.accounts().unwrap()[0].id;
    let (wake, _woken) = mpsc::channel();
    let app = App {
        store,
        http: crate::http::ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(&dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    };
    app.settings
        .update(|s| s.backfill_accounts = vec![account.0])
        .unwrap();
    // Only commands that read the store. `search_server` is left out: there
    // is no server, and the script answers it with no further results.
    let shell = mock_builder()
        .manage(Arc::new(app))
        .invoke_handler(tauri::generate_handler![
            commands::list_accounts,
            commands::get_privacy,
            commands::get_notify_settings,
            commands::get_notifications,
            commands::list_mailboxes,
            commands::focus_mailbox,
            commands::offline_mail,
            commands::list_emails,
            commands::list_conversations,
            commands::list_view_emails,
            commands::list_view_conversations,
            commands::list_conversation,
            commands::list_identities,
            commands::get_signature_state,
            commands::list_outbox,
            commands::list_failed_changes,
            commands::search_local,
            commands::search_local_in,
            calendar::list_calendars,
            calendar::list_occurrences,
            contacts::list_address_books,
            contacts::list_contacts,
            contacts::contact_photos,
            search::search_pim,
            reminders::list_reminders,
            categories::get_category_list,
            templates::get_templates,
            tray::get_tray_settings,
        ])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&shell, "main", Default::default())
        .build()
        .unwrap();
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (window, dist) = (window.clone(), dist.clone());
            std::thread::spawn(move || serve(stream, &window, &dist));
        }
    });
    println!("READY");
    // Until the script ends, whatever way it ends.
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}
