//! Asks before quitting while mail waits to be sent by this app (card
//! ux-107, D102; architecture document, "Tray").
//!
//! Every quit the user starts comes here: Quit NoMailer in the tray menu,
//! the app menu's Quit NoMailer and Cmd+Q, Quit in the Dock menu (through
//! `quit_guard` on macOS), and closing the last window: the main window
//! while the tray icon is off (through `tray::keep_running`), or any other
//! window closed last (through `last_window`). When the Outbox holds messages not yet
//! sent, or the app holds messages sent later (the server holds none of
//! them), a native dialog asks first, with Cancel as the default button.
//! "Quit anyway" changes nothing: the messages stay queued and are sent the
//! next time the app runs. A quit by the system (shutdown, restart, log out)
//! never asks.
//!
//! The store is read and the dialog shown on a thread of its own, so the
//! main thread is never blocked by the store.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nomailer_core::pim::edit::civil_text;
use nomailer_core::pim::event::{self, ViewerZone};
use nomailer_core::queue::{self, MIN_SERVER_HOLD_SECONDS, OutboxEntry};
use nomailer_core::shell::{Clock, Store};
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use tauri::{AppHandle, Manager};

use crate::mail::App;
use crate::platform::SystemClock;
use crate::tray_model::{Platform, clock};

/// The dialog's title.
pub const TITLE: &str = "Quit NoMailer?";
/// The default button: the app keeps running.
pub const CANCEL: &str = "Cancel";
/// The button that quits with every message kept as it is.
pub const QUIT_ANYWAY: &str = "Quit anyway";

/// True while the dialog is shown, so a second quit does not open another.
static ASKING: AtomicBool = AtomicBool::new(false);

/// What waits to be sent by this app.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pending {
    /// Messages in the Outbox, including those waiting out the undo-send
    /// delay.
    pub outbox: usize,
    /// Release times of messages sent later that the app holds, in seconds
    /// since the Unix epoch, earliest first.
    pub later: Vec<i64>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.outbox == 0 && self.later.is_empty()
    }
}

/// Sorts the Outbox into what the dialog counts. A draft with only a save
/// waiting is not mail to send, and a message the server holds is sent by
/// the server. A release time less than [`MIN_SERVER_HOLD_SECONDS`] away is
/// the undo-send delay (or as good as due), counted with the Outbox.
pub fn pending<'a>(entries: impl IntoIterator<Item = &'a OutboxEntry>, now: i64) -> Pending {
    let mut p = Pending::default();
    for e in entries {
        if !e.sending || e.held {
            continue;
        }
        match e.send_at {
            Some(t) if t - now >= MIN_SERVER_HOLD_SECONDS => p.later.push(t),
            _ => p.outbox += 1,
        }
    }
    p.later.sort_unstable();
    p
}

/// The dialog's text: one paragraph for the Outbox and one for messages
/// sent later, without the one that does not apply; `None` when nothing
/// waits. `wall` turns an instant into the viewer's wall clock (seconds on a
/// clock without a zone), `wall_now` is now on that clock.
pub fn text(p: &Pending, wall_now: i64, wall: impl Fn(i64) -> i64, hour12: bool) -> Option<String> {
    if p.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    match p.outbox {
        0 => {}
        1 => parts.push(
            "1 message in the Outbox hasn't been sent yet. It stays there and is sent the next \
             time you open NoMailer."
                .to_owned(),
        ),
        n => parts.push(format!(
            "{n} messages in the Outbox haven't been sent yet. They stay there and are sent the \
             next time you open NoMailer."
        )),
    }
    match p.later.as_slice() {
        [] => {}
        [at] => {
            let at = wall(*at);
            let when = if at.div_euclid(86_400) == wall_now.div_euclid(86_400) {
                format!("today at {}", clock(at, hour12))
            } else {
                format!("on {} at {}", day(at), clock(at, hour12))
            };
            parts.push(format!(
                "1 message is scheduled to send {when}. If NoMailer isn't running then, it is \
                 sent the next time you open NoMailer."
            ));
        }
        many => parts.push(format!(
            "{} messages are scheduled to send later. If NoMailer isn't running then, each is \
             sent the next time you open NoMailer.",
            many.len()
        )),
    }
    Some(parts.join("\n\n"))
}

/// "Thu 26 Nov" of a wall-clock time.
fn day(wall: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // 1970-01-01 was a Thursday.
    let weekday = DAYS[usize::try_from(wall.div_euclid(86_400).rem_euclid(7)).unwrap_or(0)];
    let text = civil_text(wall);
    let month: usize = text.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let date: u32 = text.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(1);
    let month = MONTHS[month.clamp(1, 12) - 1];
    format!("{weekday} {date} {month}")
}

/// The buttons, first one the default. On macOS (`NSAlert`) and Windows
/// (task dialog) Cancel comes first, so Return and Escape both keep the app
/// running. Through zenity on Linux the first button is its OK button and
/// the second its Cancel button, which Escape chooses.
fn buttons(platform: Platform) -> MessageButtons {
    match platform {
        Platform::Mac | Platform::Windows => {
            MessageButtons::OkCancelCustom(CANCEL.to_owned(), QUIT_ANYWAY.to_owned())
        }
        Platform::Linux => {
            MessageButtons::OkCancelCustom(QUIT_ANYWAY.to_owned(), CANCEL.to_owned())
        }
    }
}

/// Whether the answer quits. Only "Quit anyway" does, except that on Linux
/// a dialog that could not be shown (zenity missing) quits as before this
/// dialog existed, so the app can always be quit.
fn quits(platform: Platform, answer: &MessageDialogResult) -> bool {
    match answer {
        MessageDialogResult::Custom(label) => label == QUIT_ANYWAY,
        _ => platform == Platform::Linux,
    }
}

/// What follows the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Quit,
    Stay,
    /// A dialog is already shown, and its answer decides.
    Asked,
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Exit,
    Nothing,
    OpenMain,
}

/// A kept app needs a window: with every window gone and the tray icon off
/// nothing else leads back to it.
fn next(answer: Answer, windows: usize) -> Next {
    match answer {
        Answer::Quit => Next::Exit,
        Answer::Stay if windows == 0 => Next::OpenMain,
        Answer::Stay | Answer::Asked => Next::Nothing,
    }
}

/// A quit the user started: asks if mail waits, then quits.
pub fn request(handle: &AppHandle) {
    let handle = handle.clone();
    spawn(
        move || match next(answer(&handle), handle.webview_windows().len()) {
            Next::Exit => handle.exit(0),
            Next::OpenMain => {
                if let Err(e) = crate::open_main_window(&handle) {
                    crate::logging::warn("app", &format!("cannot open the main window: {e}"));
                }
            }
            Next::Nothing => {}
        },
    );
}

/// The last window closed, which quits the app: the same question, and the
/// main window opens again if the app is to keep running.
pub fn last_window_closed(handle: &AppHandle) {
    request(handle);
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new()
        .name("quit".to_owned())
        .spawn(work)
    {
        crate::logging::warn("app", &format!("cannot ask before quitting: {e}"));
    }
}

/// Quit when nothing waits or the user chose Quit anyway.
fn answer(handle: &AppHandle) -> Answer {
    if ASKING.swap(true, Ordering::SeqCst) {
        return Answer::Asked;
    }
    let quit = ask(handle);
    ASKING.store(false, Ordering::SeqCst);
    if quit { Answer::Quit } else { Answer::Stay }
}

fn ask(handle: &AppHandle) -> bool {
    let Some(app) = handle.try_state::<Arc<App>>() else {
        return true;
    };
    let Some(body) = waiting(&app) else {
        return true;
    };
    let platform = Platform::current();
    let mut dialog = MessageDialog::new()
        .set_level(MessageLevel::Info)
        .set_title(TITLE)
        .set_description(body)
        .set_buttons(buttons(platform));
    // A sheet on the main window while it is shown; otherwise a dialog of
    // its own in the middle of the screen.
    if let Some(main) = handle.get_webview_window("main")
        && main.is_visible().unwrap_or(false)
        && !main.is_minimized().unwrap_or(false)
    {
        dialog = dialog.set_parent(&main);
    }
    quits(platform, &dialog.show())
}

/// The dialog's text for what waits now, read from the store.
fn waiting(app: &App) -> Option<String> {
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    let mut entries = Vec::new();
    for account in app.store.accounts().unwrap_or_default() {
        match queue::outbox(&app.store, &SystemClock, account.id) {
            Ok(list) => entries.extend(list),
            Err(e) => crate::logging::warn("app", &format!("cannot read the Outbox: {e:?}")),
        }
    }
    let p = pending(&entries, now);
    if p.is_empty() {
        return None;
    }
    let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned());
    let until = p.later.last().copied().unwrap_or(now).max(now);
    let viewer = ViewerZone::named(&zone, event::year_of(until).saturating_add(1));
    text(
        &p,
        viewer.wall_clock(now),
        |t| viewer.wall_clock(t),
        crate::tray::hour12(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nomailer_core::model::DraftId;

    fn entry(sending: bool, held: bool, send_at: Option<i64>) -> OutboxEntry {
        OutboxEntry {
            draft: DraftId(1),
            subject: String::new(),
            to: Vec::new(),
            sending,
            failed: false,
            attempts: 0,
            error: None,
            error_kind: None,
            send_at,
            held,
            cancelling: false,
        }
    }

    const NOW: i64 = 1_795_000_000;

    #[test]
    fn the_outbox_and_sends_the_app_holds_count_and_nothing_else() {
        let entries = [
            entry(true, false, None),              // Outbox
            entry(true, false, Some(NOW + 10)),    // undo send
            entry(true, false, Some(NOW - 30)),    // due, not sent yet
            entry(true, false, Some(NOW + 7200)),  // send later, app
            entry(true, false, Some(NOW + 3600)),  // send later, app
            entry(true, true, Some(NOW + 3600)),   // the server holds it
            entry(false, false, None),             // only a save waits
            entry(false, false, Some(NOW + 3600)), // a draft, not a send
        ];
        assert_eq!(
            pending(&entries, NOW),
            Pending {
                outbox: 3,
                later: vec![NOW + 3600, NOW + 7200],
            }
        );
        assert_eq!(pending(&[], NOW), Pending::default());
    }

    #[test]
    fn a_send_a_minute_away_is_later() {
        let p = pending(
            &[entry(true, false, Some(NOW + MIN_SERVER_HOLD_SECONDS))],
            NOW,
        );
        assert_eq!((p.outbox, p.later.len()), (0, 1));
        let p = pending(
            &[entry(true, false, Some(NOW + MIN_SERVER_HOLD_SECONDS - 1))],
            NOW,
        );
        assert_eq!((p.outbox, p.later.len()), (1, 0));
    }

    /// 2026-11-26 10:00 on a clock without a zone (a Thursday).
    const THU_10: i64 = 1_795_687_200;

    fn say(p: &Pending, hour12: bool) -> Option<String> {
        // The viewer's zone is UTC here: the wall clock is the instant.
        text(p, THU_10, |t| t, hour12)
    }

    #[test]
    fn nothing_waiting_means_no_dialog() {
        assert_eq!(say(&Pending::default(), false), None);
    }

    #[test]
    fn the_design_case_has_both_paragraphs() {
        let p = Pending {
            outbox: 2,
            later: vec![THU_10 + 4 * 3600],
        };
        assert_eq!(
            say(&p, false).as_deref(),
            Some(
                "2 messages in the Outbox haven't been sent yet. They stay there and are sent \
                 the next time you open NoMailer.\n\n1 message is scheduled to send today at \
                 14:00. If NoMailer isn't running then, it is sent the next time you open \
                 NoMailer."
            )
        );
    }

    #[test]
    fn one_kind_only_drops_the_other_paragraph() {
        let outbox = Pending {
            outbox: 1,
            later: vec![],
        };
        assert_eq!(
            say(&outbox, false).as_deref(),
            Some(
                "1 message in the Outbox hasn't been sent yet. It stays there and is sent the \
                 next time you open NoMailer."
            )
        );
        let later = Pending {
            outbox: 0,
            later: vec![THU_10 + 3600, THU_10 + 7200, THU_10 + 90_000],
        };
        assert_eq!(
            say(&later, false).as_deref(),
            Some(
                "3 messages are scheduled to send later. If NoMailer isn't running then, each \
                 is sent the next time you open NoMailer."
            )
        );
    }

    #[test]
    fn another_day_names_the_day_and_the_clock_follows_the_system() {
        let p = Pending {
            outbox: 0,
            // Friday 2026-11-27 09:00.
            later: vec![THU_10 + 23 * 3600],
        };
        assert_eq!(
            say(&p, false).as_deref(),
            Some(
                "1 message is scheduled to send on Fri 27 Nov at 09:00. If NoMailer isn't \
                 running then, it is sent the next time you open NoMailer."
            )
        );
        let p = Pending {
            outbox: 0,
            later: vec![THU_10 + 4 * 3600],
        };
        assert!(say(&p, true).is_some_and(|t| t.contains("today at 2:00 PM.")));
    }

    #[test]
    fn day_names_follow_the_calendar() {
        assert_eq!(day(THU_10), "Thu 26 Nov");
        assert_eq!(day(0), "Thu 1 Jan");
        // 2027-02-28 was a Sunday; 2028-02-29 a Tuesday.
        assert_eq!(day(1_803_772_800), "Sun 28 Feb");
        assert_eq!(day(1_835_395_200), "Tue 29 Feb");
    }

    #[test]
    fn staying_with_no_window_left_opens_the_main_window() {
        assert_eq!(next(Answer::Quit, 0), Next::Exit);
        assert_eq!(next(Answer::Quit, 2), Next::Exit);
        assert_eq!(next(Answer::Stay, 0), Next::OpenMain);
        assert_eq!(next(Answer::Stay, 1), Next::Nothing);
        // The open dialog's own answer opens it.
        assert_eq!(next(Answer::Asked, 0), Next::Nothing);
    }

    #[test]
    fn cancel_is_the_default_and_only_quit_anyway_quits() {
        for platform in [Platform::Mac, Platform::Windows] {
            assert!(matches!(
                buttons(platform),
                MessageButtons::OkCancelCustom(first, second)
                    if first == CANCEL && second == QUIT_ANYWAY
            ));
            assert!(quits(
                platform,
                &MessageDialogResult::Custom(QUIT_ANYWAY.into())
            ));
            assert!(!quits(
                platform,
                &MessageDialogResult::Custom(CANCEL.into())
            ));
            // Escape in a Windows task dialog, or a dialog that failed.
            assert!(!quits(platform, &MessageDialogResult::Cancel));
        }
        assert!(matches!(
            buttons(Platform::Linux),
            MessageButtons::OkCancelCustom(first, second)
                if first == QUIT_ANYWAY && second == CANCEL
        ));
        assert!(quits(
            Platform::Linux,
            &MessageDialogResult::Custom(QUIT_ANYWAY.into())
        ));
        assert!(!quits(
            Platform::Linux,
            &MessageDialogResult::Custom(CANCEL.into())
        ));
        // zenity missing: the app still quits.
        assert!(quits(Platform::Linux, &MessageDialogResult::Cancel));
    }
}
