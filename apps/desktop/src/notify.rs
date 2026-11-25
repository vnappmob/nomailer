//! System notifications for newly arrived Inbox mail.
//!
//! The selection and wording are plain functions so they can be tested; only
//! `show` touches the notification plugin. Nothing here logs: sender names,
//! addresses and subjects never leave the notification itself.

use std::collections::HashSet;

use nomailer_core::model::{EmailId, EmailListItem};
use tauri_plugin_notification::NotificationExt;

/// How many of the newest Inbox messages are compared before and after a sync.
pub const WATCH: u32 = 50;

/// Messages of one sync that get a notification of their own.
const INDIVIDUAL: usize = 3;

/// Unread messages in `after` that were not in `before`, newest first.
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

/// What to show for a batch: up to `INDIVIDUAL` messages, then one summary.
pub fn plan(new: &[&EmailListItem]) -> Vec<(String, String)> {
    let mut out: Vec<_> = new.iter().take(INDIVIDUAL).map(|e| describe(e)).collect();
    if new.len() > INDIVIDUAL {
        out.push((
            "nomailer".to_owned(),
            format!("{} more new messages", new.len() - INDIVIDUAL),
        ));
    }
    out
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
    let unread: Vec<u32> = accounts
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
    use tauri::Manager;
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.set_badge_count(count);
    }
}

/// Shows the notifications. Failures are ignored: a missing permission or
/// notification service must not break a sync.
pub fn show(handle: &tauri::AppHandle, items: &[(String, String)]) {
    for (title, body) in items {
        let _ = handle
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use nomailer_core::backend::mail::{EmailAddress, Keyword};

    use super::*;

    fn item(id: i64, name: Option<&str>, subject: Option<&str>, seen: bool) -> EmailListItem {
        let mut keywords = BTreeSet::new();
        if seen {
            keywords.insert(Keyword::new(Keyword::SEEN));
        }
        EmailListItem {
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
        let refs: Vec<_> = items.iter().collect();
        let shown = plan(&refs);
        assert_eq!(shown.len(), 4);
        assert_eq!(shown[3].1, "2 more new messages");
        assert!(plan(&[]).is_empty());
    }
}
