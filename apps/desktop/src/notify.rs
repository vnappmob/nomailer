//! System notifications for newly arrived Inbox mail.
//!
//! The selection and wording are plain functions so they can be tested; only
//! `show` touches the notification plugin. Nothing here logs: sender names,
//! addresses and subjects never leave the notification itself.

use std::collections::{HashMap, HashSet};

use nomailer_core::model::{AccountId, EmailId, EmailListItem, MailboxId};
use serde::Serialize;
use tauri::{Emitter, Manager};

/// The event the main window receives when a new-mail notification is clicked.
pub const OPEN_EVENT: &str = "open-message";

/// The keys of a new-mail notification's `extra` data: local ids only.
const KEY_ACCOUNT: &str = "mailAccount";
const KEY_FOLDER: &str = "mailFolder";
const KEY_EMAIL: &str = "mailEmail";

/// What a click on a notification opens: a folder, and the message when the
/// notification is about one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub account_id: i64,
    pub mailbox_id: i64,
    pub email_id: Option<i64>,
}

/// One notification to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    pub body: String,
    pub target: Target,
}

/// How many of the newest Inbox messages are compared before and after a sync.
pub const WATCH: u32 = 50;

/// Messages of one sync that get a notification of their own.
const INDIVIDUAL: usize = 3;

/// Unread messages in `after` that were not in `before`, newest first.
#[cfg(test)]
pub fn fresh<'a>(before: &HashSet<EmailId>, after: &'a [EmailListItem]) -> Vec<&'a EmailListItem> {
    after
        .iter()
        .filter(|e| e.is_unread() && !before.contains(&e.id))
        .collect()
}

/// Title and body for one message: the sender, then the subject.
pub fn describe(item: &EmailListItem) -> (String, String) {
    let sender = item.from.first().map_or_else(
        || "New message".to_owned(),
        |a| {
            a.name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(&a.email)
                .to_owned()
        },
    );
    let subject = item
        .subject
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("(no subject)")
        .to_owned();
    (sender, subject)
}

/// Unread messages of the watched folders that were not known before,
/// newest first, each with the folder it was listed in.
pub fn fresh_in<'a>(
    before: &HashSet<EmailId>,
    after: &'a [(MailboxId, EmailListItem)],
) -> Vec<(MailboxId, &'a EmailListItem)> {
    after
        .iter()
        .filter(|(_, e)| e.is_unread() && !before.contains(&e.id))
        .map(|(m, e)| (*m, e))
        .collect()
}

/// What to show for a batch: up to `INDIVIDUAL` messages, then one summary,
/// which opens the folder of the first message it counts.
pub fn plan(account: AccountId, new: &[(MailboxId, &EmailListItem)]) -> Vec<Shown> {
    let mut out: Vec<_> = new
        .iter()
        .take(INDIVIDUAL)
        .map(|(m, e)| {
            let (title, body) = describe(e);
            Shown {
                title,
                body,
                target: Target {
                    account_id: account.0,
                    mailbox_id: m.0,
                    email_id: Some(e.id.0),
                },
            }
        })
        .collect();
    if let Some((m, _)) = new.get(INDIVIDUAL) {
        out.push(Shown {
            title: "NoMailer".to_owned(),
            body: format!("{} more new messages", new.len() - INDIVIDUAL),
            target: Target {
                account_id: account.0,
                mailbox_id: m.0,
                email_id: None,
            },
        });
    }
    out
}

/// The target of a clicked notification, or `None` when it is not a
/// new-mail notification (a reminder, for example).
pub fn target_of(extra: &HashMap<String, serde_json::Value>) -> Option<Target> {
    Some(Target {
        account_id: extra.get(KEY_ACCOUNT)?.as_i64()?,
        mailbox_id: extra.get(KEY_FOLDER)?.as_i64()?,
        email_id: extra.get(KEY_EMAIL).and_then(serde_json::Value::as_i64),
    })
}

/// Handles a click on a new-mail notification: brings the main window
/// forward and asks it to open the message. Notifications of other kinds
/// and their actions are left alone (card p2-39: called by `os_notify`).
pub fn on_response(
    handle: &tauri::AppHandle,
    action: &str,
    extra: &HashMap<String, serde_json::Value>,
) {
    if action != crate::os_notify::TAP {
        return;
    }
    let Some(target) = target_of(extra) else {
        return;
    };
    let Some(main) = handle.get_webview_window("main") else {
        return;
    };
    // macOS may activate another application on the click (a development
    // build posts as Terminal), so the window is brought forward here.
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
    let _ = handle.emit_to("main", OPEN_EVENT, target);
}

/// The number for the Dock icon: unread messages in every Inbox, or `None`
/// (no badge) when the setting is off or nothing is unread.
pub fn badge_count(enabled: bool, inbox_unread: &[u32]) -> Option<i64> {
    if !enabled {
        return None;
    }
    let total: i64 = inbox_unread.iter().map(|n| i64::from(*n)).sum();
    (total > 0).then_some(total)
}

/// Whether to ask the system for the notification permission now (card
/// ux-111): when either feature that needs it is on and the user has a mail
/// account, so a fresh install with an empty account list stays quiet until
/// the first account is added.
fn should_ask_permission(notifications: bool, dock_badge: bool, mail_accounts: usize) -> bool {
    (notifications || dock_badge) && mail_accounts > 0
}

/// Asks for the notification permission when [`should_ask_permission`]
/// says so. Called at start-up, after an account is added and when the user
/// turns notifications or the Dock badge on; only the first call of a run
/// reaches the system (`os_notify`).
pub fn ask_permission_if_wanted(app: &crate::mail::App) {
    use nomailer_core::shell::Store;
    let Some(handle) = app.handle.get() else {
        return;
    };
    let Ok(accounts) = app.store.accounts() else {
        return;
    };
    let count = crate::mail::mail_accounts(accounts)
        .iter()
        .filter(|a| !a.is_linked())
        .count();
    let settings = app.settings.get();
    if should_ask_permission(app.settings.notifications(), settings.dock_badge, count) {
        crate::os_notify::request_permission(handle);
    }
}

/// Sets or clears the Dock badge from the stored Inbox counts. Failures are
/// ignored: a platform without badges must not break a sync.
pub fn refresh_badge(app: &crate::mail::App) {
    use nomailer_core::backend::mail::MailboxRole;
    use nomailer_core::shell::Store;
    let Some(handle) = app.handle.get() else {
        return;
    };
    let Ok(accounts) = app.store.accounts() else {
        return;
    };
    // Every Inbox of the user's own accounts (All Inboxes, D50): shared
    // mailboxes reached as linked accounts are left out.
    let unread: Vec<u32> = crate::mail::mail_accounts(accounts)
        .iter()
        .filter(|a| !a.is_linked())
        .filter_map(|a| app.store.mailboxes(a.id).ok())
        .flat_map(|boxes| {
            boxes
                .into_iter()
                .filter(|m| m.role == Some(MailboxRole::Inbox))
                .map(|m| m.unread.unwrap_or(0))
        })
        .collect();
    let count = badge_count(app.settings.get().dock_badge, &unread);
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.set_badge_count(count);
    }
    // The tray counts the same Inboxes (card ux-107).
    crate::tray::nudge();
}

/// What a new-mail notification carries: local ids only.
fn post_of(item: &Shown) -> crate::os_notify::Post {
    let mut extra = serde_json::Map::new();
    extra.insert(KEY_ACCOUNT.to_owned(), item.target.account_id.into());
    extra.insert(KEY_FOLDER.to_owned(), item.target.mailbox_id.into());
    if let Some(email) = item.target.email_id {
        extra.insert(KEY_EMAIL.to_owned(), email.into());
    }
    crate::os_notify::Post {
        title: item.title.clone(),
        body: item.body.clone(),
        category: None,
        extra,
    }
}

/// Shows the notifications. Failures are ignored: a missing permission or
/// notification service must not break a sync.
pub fn show(handle: &tauri::AppHandle, items: &[Shown]) {
    for item in items {
        crate::os_notify::post(handle, post_of(item));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn permission_is_asked_only_with_a_setting_on_and_an_account() {
        assert!(super::should_ask_permission(true, false, 1));
        assert!(super::should_ask_permission(false, true, 2));
        assert!(super::should_ask_permission(true, true, 1));
        assert!(!super::should_ask_permission(false, false, 3));
        assert!(!super::should_ask_permission(true, true, 0));
    }

    use std::collections::BTreeSet;

    use nomailer_core::backend::mail::{EmailAddress, Keyword};

    use super::*;

    fn item(id: i64, name: Option<&str>, subject: Option<&str>, seen: bool) -> EmailListItem {
        let mut keywords = BTreeSet::new();
        if seen {
            keywords.insert(Keyword::new(Keyword::SEEN));
        }
        EmailListItem {
            importance: Default::default(),
            id: EmailId(id),
            subject: subject.map(str::to_owned),
            from: vec![EmailAddress {
                name: name.map(str::to_owned),
                email: "a@example.test".into(),
            }],
            to: Vec::new(),
            received_at: Some(id),
            keywords,
            preview: None,
            has_attachment: false,
            in_sent_or_drafts: false,
        }
    }

    #[test]
    fn only_unknown_unread_messages_are_fresh() {
        let before: HashSet<_> = [EmailId(1)].into();
        let after = vec![
            item(3, None, Some("c"), false),
            item(2, None, Some("b"), true),
            item(1, None, Some("a"), false),
        ];
        let new = fresh(&before, &after);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].id, EmailId(3));
    }

    #[test]
    fn the_title_is_the_name_or_else_the_address() {
        let named = item(1, Some("Alice"), Some("Hello"), false);
        assert_eq!(describe(&named), ("Alice".into(), "Hello".into()));
        let bare = item(2, Some(" "), None, false);
        assert_eq!(
            describe(&bare),
            ("a@example.test".into(), "(no subject)".into())
        );
    }

    #[test]
    fn the_badge_counts_every_inbox_and_can_be_off() {
        assert_eq!(badge_count(true, &[2, 3]), Some(5));
        assert_eq!(badge_count(true, &[0, 0]), None);
        assert_eq!(badge_count(true, &[]), None);
        assert_eq!(badge_count(false, &[4]), None);
    }

    #[test]
    fn a_large_batch_is_summarized() {
        let items: Vec<_> = (1..=5).map(|i| item(i, None, Some("s"), false)).collect();
        let refs: Vec<_> = items.iter().map(|e| (MailboxId(9), e)).collect();
        let shown = plan(AccountId(2), &refs);
        assert_eq!(shown.len(), 4);
        assert_eq!(shown[3].body, "2 more new messages");
        assert_eq!(
            shown[3].target,
            Target {
                account_id: 2,
                mailbox_id: 9,
                email_id: None
            }
        );
        assert!(plan(AccountId(2), &[]).is_empty());
    }

    #[test]
    fn each_notification_opens_its_message_in_its_folder() {
        let rows = vec![
            (MailboxId(4), item(3, None, Some("c"), false)),
            (MailboxId(5), item(2, None, Some("b"), true)),
            (MailboxId(5), item(1, None, Some("a"), false)),
        ];
        let new = fresh_in(&HashSet::new(), &rows);
        let shown = plan(AccountId(7), &new);
        let targets: Vec<_> = shown.iter().map(|s| s.target).collect();
        assert_eq!(
            targets,
            [
                Target {
                    account_id: 7,
                    mailbox_id: 4,
                    email_id: Some(3)
                },
                Target {
                    account_id: 7,
                    mailbox_id: 5,
                    email_id: Some(1)
                },
            ]
        );
    }

    #[test]
    fn a_posted_notification_routes_back_to_its_message() {
        let shown = Shown {
            title: "Alice".into(),
            body: "Hello".into(),
            target: Target {
                account_id: 1,
                mailbox_id: 2,
                email_id: Some(3),
            },
        };
        let post = post_of(&shown);
        assert_eq!(post.category, None);
        let extra: HashMap<String, serde_json::Value> = post.extra.into_iter().collect();
        assert_eq!(target_of(&extra), Some(shown.target));
    }

    #[test]
    fn only_new_mail_notifications_have_a_target() {
        let mut extra = HashMap::new();
        extra.insert("eventId".to_owned(), serde_json::json!(5));
        assert_eq!(target_of(&extra), None);
        extra.insert(KEY_ACCOUNT.to_owned(), serde_json::json!(1));
        extra.insert(KEY_FOLDER.to_owned(), serde_json::json!(2));
        assert_eq!(
            target_of(&extra),
            Some(Target {
                account_id: 1,
                mailbox_id: 2,
                email_id: None
            })
        );
        extra.insert(KEY_EMAIL.to_owned(), serde_json::json!(3));
        assert_eq!(target_of(&extra).and_then(|t| t.email_id), Some(3));
        // The payload the UI reads.
        let json = serde_json::to_value(target_of(&extra).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"accountId": 1, "mailboxId": 2, "emailId": 3})
        );
    }
}
