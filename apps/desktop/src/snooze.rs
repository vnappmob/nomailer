//! Snoozed mail coming back (card ux-56, D61).
//!
//! The core decides what is due (`nomailer_core::snooze::wake`) and queues
//! the changes; this module supplies the clock, checks on a timer and after
//! each mail sync, tells the UI, and shows a notification for each message
//! that came back. The check also runs while offline: the changes wait in
//! the queue, and the message is back in the local Inbox at once. Nothing
//! here logs a subject or an address.

use std::sync::Arc;
use std::time::Duration;

use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::shell::{Clock, Store};
use tauri::Emitter;

use crate::mail::App;
use crate::platform::SystemClock;

/// How often snoozed mail is looked at. Snooze times are to the minute.
const TICK: Duration = Duration::from_secs(20);

/// Wakes what is due for one account or all; tells the UI and announces
/// each message. Returns how many came back.
pub fn wake(app: &App, account: Option<AccountId>) -> usize {
    let woken = match nomailer_core::snooze::wake(
        &app.store,
        &SystemClock,
        account,
        SystemClock.now_unix_millis(),
    ) {
        Ok(w) => w,
        Err(e) => {
            crate::logging::warn("snooze", &format!("wake: {e}"));
            return 0;
        }
    };
    if woken.is_empty() {
        return 0;
    }
    crate::logging::info("snooze", &format!("{} snoozed messages back", woken.len()));
    app.wake_queue();
    if let Some(handle) = app.handle.get() {
        let mut accounts: Vec<i64> = woken.iter().map(|w| w.account.0).collect();
        accounts.dedup();
        for a in accounts {
            let _ = handle.emit(crate::push::MAIL_CHANGED, a);
        }
        if app.settings.notifications() {
            announce(
                app,
                handle,
                &woken
                    .iter()
                    .map(|w| (w.account, w.email))
                    .collect::<Vec<_>>(),
            );
        }
    }
    woken.len()
}

fn announce(app: &App, handle: &tauri::AppHandle, woken: &[(AccountId, EmailId)]) {
    let mut shown = Vec::new();
    for (account, email) in woken.iter().take(3) {
        let Ok(Some(item)) = app.store.email(*email) else {
            continue;
        };
        let inbox = app.store.mailboxes(*account).ok().and_then(|list| {
            list.into_iter()
                .find(|m| m.role == Some(nomailer_core::backend::mail::MailboxRole::Inbox))
        });
        let Some(inbox) = inbox else { continue };
        let (sender, subject) = crate::notify::describe(&item);
        shown.push(crate::notify::Shown {
            title: format!("Back from snooze: {sender}"),
            body: subject,
            target: crate::notify::Target {
                account_id: account.0,
                mailbox_id: inbox.id.0,
                email_id: Some(email.0),
            },
        });
    }
    crate::notify::show(handle, &shown);
}

/// Starts the timer.
pub fn start(app: Arc<App>) {
    std::thread::spawn(move || {
        loop {
            wake(&app, None);
            std::thread::sleep(TICK);
        }
    });
}
