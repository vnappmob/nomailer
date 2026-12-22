//! Conformance tests shared by the store implementations.
//!
//! Each check takes a fresh, empty store. A store crate runs all of them
//! with [`conformance!`]:
//!
//! ```ignore
//! nomailer_store_tests::conformance!(MyStore::new());
//! ```
//!
//! The checks cover the mail path that every store implements: accounts,
//! mailboxes, emails and memberships, conversations, bodies, email changes
//! with stored counts, the operation queue's generic methods, and the sync
//! engine running against the store with a scripted backend.

// Test code: a failed expectation panics.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)]

use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary,
    IdCount, IdPage, Keyword, ListedPage, ListedPages, MailBackend, MailCapabilities, MailError,
    MailboxChange, MailboxRole, PageAsk, PageCursor, PageRequest, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::submit::{
    OutgoingReport, RemoteIdentity, RemoteIdentityId, WriteCheckpoint,
};
use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::model::{
    AccountId, ArrivalState, DownloadSpeed, DraftContent, DraftId, DraftSource, DraftStatus,
    EmailId, IdentityId, ListSort, LocalSignature, MailboxId, NewAccount, NewDraft, OperationKind,
    OperationState, PendingReport, QuotaStatus, QuotaUsage, Quote, ReadFilter, ReceiptRequests,
    ReplySignature, RulesSave, RulesScript, SearchFilters, SortKey,
};
use nomailer_core::pim::PimStore;
use nomailer_core::prefetch::{Background, PauseReason, Step};
use nomailer_core::queue;
use nomailer_core::reconcile::{self, CheckMemo, Repair, RepairReport, RepairStep};
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::persistence::{BodyPolicy, BodyQuery, Eviction};
use nomailer_core::shell::{BackgroundConditions, UnknownConditions};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{
    BackfillStep, PagesStep, backfill_order, backfill_pages, backfill_step, raw_message,
    sync_account,
};

mod during_sync;
pub use during_sync::*;

/// Generates one `#[test]` per check, each with a store made by `$make`.
#[macro_export]
macro_rules! conformance {
    ($make:expr) => {
        $crate::conformance!(@tests $make;
            accounts_are_created_listed_and_deleted,
            accounts_keep_the_order_the_user_chose,
            accounts_keep_the_colour_the_user_chose,
            accounts_can_be_hidden_from_the_folder_pane,
            a_paired_account_outlives_its_mail_account,
            connection_settings_change_in_place,
            email_samples_are_the_newest_of_a_mailbox,
            same_mailbox_check_compares_fingerprint_and_sample,
            same_mailbox_check_of_a_downloading_backend_samples_the_inbox,
            mailboxes_are_replaced_by_server_id,
            emails_are_listed_newest_first,
            emails_are_removed_and_cleared,
            mailbox_sync_states_are_kept_per_mailbox,
            backfill_state_is_kept_per_mailbox,
            missing_ids_and_stored_counts_answer_the_backfill,
            conversations_group_by_thread,
            unified_views_select_by_role_and_keyword_across_accounts,
            search_scope_merges_accounts_newest_first,
            search_treats_d_with_stroke_as_d,
            all_inboxes_conversations_stay_within_their_account,
            read_filter_selects_by_seen_in_folders_and_views,
            read_filter_selects_conversations_by_any_unread,
            held_emails_stay_in_lists_by_read_state,
            list_filters_select_flagged_to_me_and_attachments,
            importance_is_kept_listed_and_learned_from_the_stored_message,
            drafts_keep_their_importance,
            drafts_keep_plain_text,
            drafts_keep_their_sensitivity,
            pinned_emails_and_conversations_come_first,
            conversations_sort_by_their_newest_email,
            list_rows_carry_recipients_attachments_and_sent_or_drafts,
            folder_lists_follow_dates_through_moves_and_updates,
            conversation_of_spans_mailboxes,
            emails_without_thread_are_listed,
            raw_bodies_are_kept,
            shown_images_are_remembered_per_email,
            emails_without_body_follow_the_query,
            a_batch_of_bodies_is_stored_whole,
            body_policy_is_kept_on_the_parent,
            eviction_follows_the_designed_order,
            email_changes_adjust_counts,
            queued_keyword_changes_replace_waiting_ones,
            operations_move_through_their_states,
            emails_by_remote_keep_the_order_given,
            recent_senders_are_newest_first_and_unique,
            recent_correspondents_count_senders_and_recipients,
            dismissed_suggestions_are_kept_per_account,
            emails_are_found_by_sender_or_recipient_address,
            a_contacts_mail_and_events_are_found_by_address,
            rules_run_on_stored_mail_through_the_queue,
            identities_keep_server_order_and_drop_with_the_server,
            signature_saves_replace_each_other_and_survive_a_refresh,
            templates_are_stored_queued_replaced_and_deleted,
            templates_follow_the_server_without_losing_waiting_edits,
            templates_go_with_their_account,
            reply_signatures_are_local_and_survive_a_refresh,
            local_signatures_show_while_the_server_keeps_their_version,
            auto_reply_saves_replace_each_other,
            rule_saves_replace_each_other_and_keep_the_server_support,
            rules_scripts_keep_their_state,
            local_rules_are_kept_apart_from_the_server_state,
            the_arrival_mark_is_kept_per_account,
            folders_made_here_survive_a_replaced_folder_list,
            mail_only_in_folders_is_listed_for_deletion,
            a_folder_change_and_local_rules_are_stored_together,
            drafts_are_created_saved_and_listed,
            sending_drops_waiting_saves_and_freezes_the_draft,
            a_failed_send_can_be_reopened,
            a_scheduled_send_is_held_cancelled_and_purged,
            quota_is_stored_per_account,
            discarding_queues_removal_only_when_copies_may_exist,
            moving_a_draft_copies_it_and_discards_the_old_one,
            a_drafts_quote_can_be_dropped,
            draft_attachments_follow_the_draft,
            a_draft_is_matched_to_its_copy_by_message_id,
            deleting_an_account_deletes_its_drafts,
            sync_stores_and_updates_mail,
            removed_counts_only_rows_the_store_held,
            unread_counts_keep_pending_changes_through_a_sync,
            no_reader_sees_the_state_before_a_change,
            a_change_made_elsewhere_afterwards_wins,
            a_folder_created_during_a_sync_is_kept,
            a_dismissed_change_is_not_laid_over_an_answer,
            older_pages_do_not_undo_a_finished_change,
            queued_changes_are_laid_over_in_their_order,
            a_moved_email_with_a_new_id_is_listed_once,
            emails_to_read_again_go_with_the_accounts_mail,
            an_id_the_server_cannot_read_does_not_stop_a_sync,
            a_change_undone_blindly_is_read_again,
            a_change_undone_blindly_keeps_the_later_ones,
            an_email_deleted_elsewhere_goes_after_its_change,
            random_changes_during_syncs_never_show_an_older_state,
            backfill_fills_every_folder_in_order_and_resumes,
            backfill_in_rounds_fills_several_folders_at_once,
            backfill_pages_with_summaries_stop_at_a_failed_page,
            backfill_skips_what_is_gone_and_restarts_a_stale_cursor,
            backfill_starts_again_after_a_reset,
            backfilled_pages_keep_queued_changes,
            reconciliation_finds_an_id_the_second_cursor_skipped,
            repair_removes_what_the_server_lost_and_keeps_what_a_listing_skipped,
            a_repair_that_does_not_converge_waits_for_new_counts,
            background_work_follows_the_designed_order,
            prefetch_keeps_the_cache_within_its_limit,
            prefetch_skips_what_the_server_no_longer_has_until_a_sync,
            paused_conditions_leave_only_the_demanded_folder,
            downloading_accounts_have_no_background_work,
            per_mailbox_sync_keeps_a_state_per_mailbox,
            a_scan_refetches_only_the_stored_window,
            threading_rows_are_selected_by_id_reference_thread_and_subject,
            local_threading_joins_and_merges_threads_as_mail_arrives,
            folder_lists_sort_by_every_key_in_both_directions,
            folder_changes_apply_and_replace_waiting_ones,
            filters_select_by_recipient_subject_and_flag,
            a_reply_keeps_its_source,
            keyword_filter_and_prefix_query_match_whole_keywords,
            draft_receipts_are_kept,
            reports_are_queued_with_their_checkpoint,
            linked_accounts_are_reconciled_and_go_with_their_parent,
            principals_are_kept_per_account,
            directory_listing_marks_principals,
            folder_access_is_stored_and_shares_are_queued,
            collection_shares_wait_until_the_server_confirms_them,
            new_collections_are_placeholders_until_the_server_confirms_them,
            a_draft_keeps_the_address_it_is_sent_on_behalf_of,
            a_linked_account_sends_through_its_parent,
            a_support_report_is_sent_through_the_queue,
            without_submission_rights_a_linked_account_sends_as_the_user,
            on_behalf_of_is_accepted_only_for_a_linked_owner_who_allows_it,
            folders_are_created_only_where_the_rights_allow,
            a_linked_account_goes_only_after_two_syncs_without_it,
            read_only_folders_refuse_changes,
            pim_blobs_are_kept_per_account,
            refused_changes_are_kept_per_account_newest_first,
            a_rebuild_keeps_exactly_what_stays,
            a_rebuild_keeps_downloaded_mail_as_local_folders,
            held_changes_wait_for_their_message_and_drop_when_folders_are_complete,
            restarted_downloads_keep_the_mail_as_local,
            earlier_refused_changes_are_never_retried_after_a_rebuild,
        );
    };
    (@tests $make:expr; $($name:ident),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                $crate::$name(&$make);
            }
        )*
    };
}

/// Drives a future that never waits, as the scripted backend's do.
fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted backend never waits"),
    }
}

fn account<S: Store>(store: &S) -> AccountId {
    store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap()
}

fn mailbox(id: &str, name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: Some(10),
        unread_emails: Some(5),
    }
}

fn email(id: &str, mailboxes: &[&str], received_at: Option<i64>, seen: bool) -> EmailSummary {
    let mut keywords = BTreeSet::new();
    if seen {
        keywords.insert(Keyword::new(Keyword::SEEN));
    }
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: mailboxes
            .iter()
            .map(|m| RemoteMailboxId((*m).into()))
            .collect(),
        message_id: Some(format!("{id}@example.test")),
        thread_id: None,
        references: Vec::new(),
        subject: Some(format!("Subject {id}")),
        from: vec![EmailAddress {
            name: Some("Carol Jones".into()),
            email: "carol@example.org".into(),
        }],
        to: Vec::new(),
        received_at,
        keywords,
        size: 100,
        preview: Some("preview".into()),
        has_attachment: false,
    }
}

fn threaded(mut e: EmailSummary, thread: &str) -> EmailSummary {
    e.thread_id = Some(thread.into());
    e
}

/// An email for local threading: `refs` and the message id get the
/// `@example.test` suffix.
fn reply(id: &str, refs: &[&str], subject: &str, at: i64) -> EmailSummary {
    let mut e = email(id, &["a"], Some(at), false);
    e.references = refs.iter().map(|r| format!("{r}@example.test")).collect();
    e.subject = Some(subject.into());
    e
}

fn thread_of<S: Store>(store: &S, account: AccountId, remote: &str) -> Option<String> {
    let id = store
        .email_by_remote(account, &rid(remote))
        .unwrap()
        .unwrap();
    store
        .threading_rows(
            account,
            &nomailer_core::shell::persistence::ThreadingLookup {
                ids: vec![format!("{remote}@example.test")],
                ..Default::default()
            },
        )
        .unwrap()
        .into_iter()
        .find(|r| r.email == id)
        .and_then(|r| r.thread_id)
}

fn rid(id: &str) -> RemoteEmailId {
    RemoteEmailId(id.into())
}

fn local<S: Store>(store: &S, account: AccountId, remote: &str) -> MailboxId {
    store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == remote)
        .unwrap()
        .id
}

fn subjects(list: &[nomailer_core::model::EmailListItem]) -> Vec<String> {
    list.iter()
        .map(|e| e.subject.clone().unwrap_or_default())
        .collect()
}

/// An account with Inbox `a` and folder `h`.
fn with_mailboxes<S: Store>(store: &S) -> AccountId {
    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
            ],
        )
        .unwrap();
    account
}

pub fn accounts_are_created_listed_and_deleted<S: Store>(store: &S) {
    let first = account(store);
    let second = account(store);
    assert_ne!(first, second);
    let listed: Vec<AccountId> = store.accounts().unwrap().iter().map(|a| a.id).collect();
    assert_eq!(listed, vec![first, second]);
    store.rename_account(second, "Renamed").unwrap();
    assert_eq!(store.account(second).unwrap().unwrap().name, "Renamed");
    store.set_mail_state(first, Some("s1")).unwrap();
    assert_eq!(
        store.account(first).unwrap().unwrap().mail_state.as_deref(),
        Some("s1")
    );
    store
        .replace_mailboxes(first, &[mailbox("a", "Inbox", None)])
        .unwrap();
    store
        .upsert_emails(first, &[email("e1", &["a"], Some(1), true)])
        .unwrap();
    store.delete_account(first).unwrap();
    assert!(store.account(first).unwrap().is_none());
    assert!(store.mailboxes(first).unwrap().is_empty());
    assert!(
        store
            .emails_by_remote(first, &[rid("e1")])
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.accounts().unwrap().len(), 1);
}

/// A CalDAV and CardDAV account paired with the mail account it was found
/// from (card p5-15, D83): the pairing and the shared password are kept,
/// can be ended, and end when the mail account is removed, while the paired
/// account stays.
pub fn a_paired_account_outlives_its_mail_account<S: Store>(store: &S) {
    let mail = account(store);
    let dav = account(store);
    let other = account(store);
    let fresh = store.account(dav).unwrap().unwrap();
    assert_eq!((fresh.paired_with, fresh.paired_secret), (None, false));

    store.set_account_pairing(dav, Some(mail), true).unwrap();
    let a = store.account(dav).unwrap().unwrap();
    assert_eq!((a.paired_with, a.paired_secret), (Some(mail), true));
    assert!(store.set_account_pairing(dav, Some(dav), false).is_err());
    // Without a pair there is no shared password.
    store.set_account_pairing(other, None, true).unwrap();
    assert!(!store.account(other).unwrap().unwrap().paired_secret);
    // Pairing that ignores an unknown account changes nothing.
    store
        .set_account_pairing(AccountId(9_999_999), Some(mail), true)
        .unwrap();

    store.set_account_pairing(dav, Some(mail), false).unwrap();
    assert!(!store.account(dav).unwrap().unwrap().paired_secret);
    store.set_account_pairing(dav, Some(mail), true).unwrap();
    store.delete_account(mail).unwrap();
    let left = store.account(dav).unwrap().unwrap();
    assert_eq!((left.paired_with, left.paired_secret), (None, false));
    assert_eq!(store.accounts().unwrap().len(), 2);
}

pub fn accounts_keep_the_order_the_user_chose<S: Store>(store: &S) {
    let first = account(store);
    let second = account(store);
    let third = account(store);
    // Oldest first until the user orders them.
    assert_eq!(store.account_order().unwrap(), vec![first, second, third]);
    // Unknown ids are ignored; accounts left out follow, oldest first.
    store
        .set_account_order(&[third, AccountId(9999), first])
        .unwrap();
    assert_eq!(store.account_order().unwrap(), vec![third, first, second]);
    // `accounts` stays oldest first.
    let listed: Vec<AccountId> = store.accounts().unwrap().iter().map(|a| a.id).collect();
    assert_eq!(listed, vec![first, second, third]);
    // An account added later comes last; a deleted one leaves the order.
    let fourth = account(store);
    store.delete_account(first).unwrap();
    assert_eq!(store.account_order().unwrap(), vec![third, second, fourth]);
    store.set_account_order(&[second, fourth, third]).unwrap();
    assert_eq!(store.account_order().unwrap(), vec![second, fourth, third]);
}

fn colour_of<S: Store>(store: &S, id: AccountId) -> Option<u8> {
    store
        .accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == id)
        .and_then(|a| a.colour)
}

pub fn accounts_can_be_hidden_from_the_folder_pane<S: Store>(store: &S) {
    let first = account(store);
    let second = account(store);
    let pane = |store: &S, id| store.account(id).unwrap().unwrap().in_pane;
    // A new account has a section.
    assert!(pane(store, first) && pane(store, second));
    // Hiding one leaves the other, and the order and colour alone.
    store.set_account_order(&[second, first]).unwrap();
    store.set_account_colour(first, Some(6)).unwrap();
    store.set_account_in_pane(first, false).unwrap();
    assert!(!pane(store, first) && pane(store, second));
    assert_eq!(store.account_order().unwrap(), vec![second, first]);
    assert_eq!(colour_of(store, first), Some(6));
    // Showing it again; unknown accounts are ignored.
    store.set_account_in_pane(first, true).unwrap();
    assert!(pane(store, first));
    store.set_account_in_pane(AccountId(9999), false).unwrap();
}

pub fn accounts_keep_the_colour_the_user_chose<S: Store>(store: &S) {
    // New accounts take the first colour no other account uses.
    let first = account(store);
    let second = account(store);
    let third = account(store);
    assert_eq!(colour_of(store, first), Some(1));
    assert_eq!(colour_of(store, second), Some(2));
    assert_eq!(colour_of(store, third), Some(3));
    // A chosen colour is kept, and reordering does not change it.
    store.set_account_colour(second, Some(7)).unwrap();
    store.set_account_order(&[third, second, first]).unwrap();
    assert_eq!(colour_of(store, second), Some(7));
    assert_eq!(colour_of(store, first), Some(1));
    // A colour outside the palette is refused and changes nothing.
    assert!(store.set_account_colour(second, Some(0)).is_err());
    assert!(store.set_account_colour(second, Some(9)).is_err());
    assert_eq!(colour_of(store, second), Some(7));
    // Unknown accounts are ignored.
    store.set_account_colour(AccountId(9999), Some(4)).unwrap();
    // A colour freed by deleting an account goes to the next new account.
    store.delete_account(first).unwrap();
    let fourth = account(store);
    assert_eq!(colour_of(store, fourth), Some(1));
    // None gives the account the first colour the others leave free.
    store.set_account_colour(third, None).unwrap();
    assert_eq!(colour_of(store, third), Some(2));
    // With all eight in use, a new account takes its place in the order.
    for _ in 0..6 {
        account(store);
    }
    let ninth = account(store);
    let colour = colour_of(store, ninth).unwrap();
    assert!((1..=8).contains(&colour));
}

pub fn mailboxes_are_replaced_by_server_id<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    store.set_mailbox_listing(inbox, Some(50), true).unwrap();
    store
        .upsert_emails(account, &[email("e1", &["a", "h"], Some(1), true)])
        .unwrap();
    let mut renamed = mailbox("a", "Renamed", Some(MailboxRole::Inbox));
    renamed.parent = Some(RemoteMailboxId("z".into()));
    renamed.unread_emails = None;
    store
        .replace_mailboxes(account, &[renamed, mailbox("n", "New", None)])
        .unwrap();
    let list = store.mailboxes(account).unwrap();
    assert_eq!(list.len(), 2);
    let a = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(a.name, "Renamed");
    assert_eq!(a.parent, Some(RemoteMailboxId("z".into())));
    assert_eq!(a.unread, None);
    // The listing mark is the store's, not the server's.
    assert_eq!((a.list_before, a.list_complete), (Some(50), true));
    assert!(store.mailbox(projects).unwrap().is_none());
    // A role found on a later listing replaces the stored one, so an
    // account added before a backend learned to recognise its Drafts
    // folder gets it on its next sync.
    let new = local(store, account, "n");
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Renamed", Some(MailboxRole::Inbox)),
                mailbox("n", "New", Some(MailboxRole::Drafts)),
            ],
        )
        .unwrap();
    assert_eq!(
        store.mailbox(new).unwrap().unwrap().role,
        Some(MailboxRole::Drafts)
    );
    let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
    assert_eq!(
        store.email_mailboxes(e1).unwrap(),
        vec![RemoteMailboxId("a".into())]
    );
}

pub fn emails_are_listed_newest_first<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    store
        .upsert_emails(
            account,
            &[
                email("old", &["a"], Some(100), true),
                email("undated", &["a"], None, true),
                email("new", &["a", "unknown"], Some(300), false),
                email("mid", &["a"], Some(200), true),
                email("elsewhere", &["h"], Some(400), true),
            ],
        )
        .unwrap();
    let all = store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
        .unwrap();
    assert_eq!(
        subjects(&all),
        [
            "Subject new",
            "Subject mid",
            "Subject old",
            "Subject undated"
        ]
    );
    assert!(all[0].is_unread());
    let second = store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 1, 2)
        .unwrap();
    assert_eq!(subjects(&second), ["Subject mid", "Subject old"]);
    // An update keeps the local id and replaces the memberships.
    let id = all[0].id;
    let mut moved = email("new", &["h"], Some(300), true);
    moved.subject = Some("Changed".into());
    store.upsert_emails(account, &[moved]).unwrap();
    assert_eq!(
        store.email(id).unwrap().unwrap().subject.as_deref(),
        Some("Changed")
    );
    assert_eq!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        3
    );
    let locator = store.email_locator(id).unwrap().unwrap();
    assert_eq!((locator.account, locator.remote_id), (account, rid("new")));
}

pub fn emails_are_removed_and_cleared<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["a"], Some(2), true),
            ],
        )
        .unwrap();
    let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
    store.set_raw_body(e1, b"raw", 0).unwrap();
    store
        .remove_emails(account, &[rid("e1"), rid("gone")])
        .unwrap();
    assert!(store.email(e1).unwrap().is_none());
    assert!(store.raw_body(e1).unwrap().is_none());
    assert_eq!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        1
    );
    store.set_mailbox_listing(inbox, Some(2), true).unwrap();
    store.clear_emails(account).unwrap();
    assert!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .is_empty()
    );
    let m = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!((m.list_before, m.list_complete), (None, false));
}

/// The header backfill's place per mailbox (D49): kept across a refresh
/// of the mailbox list, cleared with the account's emails.
pub fn backfill_state_is_kept_per_mailbox<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    let fresh = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(
        (fresh.backfill_cursor.as_deref(), fresh.backfill_done),
        (None, false)
    );
    store
        .set_mailbox_backfill(inbox, Some("100:2"), false)
        .unwrap();
    store.set_mailbox_backfill(projects, None, true).unwrap();
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
            ],
        )
        .unwrap();
    let a = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(
        (a.backfill_cursor.as_deref(), a.backfill_done),
        (Some("100:2"), false)
    );
    let h = store.mailbox(projects).unwrap().unwrap();
    assert_eq!(
        (h.backfill_cursor.as_deref(), h.backfill_done),
        (None, true)
    );
    store.clear_emails(account).unwrap();
    for id in [inbox, projects] {
        let m = store.mailbox(id).unwrap().unwrap();
        assert_eq!(
            (m.backfill_cursor.as_deref(), m.backfill_done),
            (None, false)
        );
    }
}

/// The ids a backfill page must fetch, and the stored count per mailbox
/// for its progress (D49).
pub fn missing_ids_and_stored_counts_answer_the_backfill<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["a", "h"], Some(2), true),
            ],
        )
        .unwrap();
    store
        .upsert_emails(other, &[email("e3", &["a"], Some(3), true)])
        .unwrap();
    assert_eq!(
        store
            .missing_remote_ids(account, &[rid("e3"), rid("e1"), rid("x"), rid("e2")])
            .unwrap(),
        [rid("e3"), rid("x")]
    );
    assert!(store.missing_remote_ids(account, &[]).unwrap().is_empty());
    let mut counts = store.mailbox_stored_counts(account).unwrap();
    counts.sort();
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    let mut expected = vec![(inbox, 2), (projects, 1)];
    expected.sort();
    assert_eq!(counts, expected);
}

pub fn mailbox_sync_states_are_kept_per_mailbox<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    assert_eq!(store.mailbox_sync_state(inbox).unwrap(), None);
    store.set_mailbox_sync_state(inbox, Some("s1")).unwrap();
    store.set_mailbox_sync_state(projects, Some("s2")).unwrap();
    // A new mailbox list keeps the states of mailboxes that remain.
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
            ],
        )
        .unwrap();
    assert_eq!(
        store.mailbox_sync_state(inbox).unwrap().as_deref(),
        Some("s1")
    );
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["h"], Some(2), true),
                email("e3", &["a"], Some(3), true),
            ],
        )
        .unwrap();
    let mut ids = store.remote_ids_in_mailbox(inbox).unwrap();
    ids.sort();
    assert_eq!(ids, vec![rid("e1"), rid("e3")]);
    store.set_mailbox_sync_state(projects, None).unwrap();
    assert_eq!(store.mailbox_sync_state(projects).unwrap(), None);
    store.clear_emails(account).unwrap();
    assert_eq!(store.mailbox_sync_state(inbox).unwrap(), None);
    assert!(store.remote_ids_in_mailbox(inbox).unwrap().is_empty());
}

pub fn conversations_group_by_thread<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    store
        .upsert_emails(
            account,
            &[
                threaded(email("t1", &["a"], Some(100), true), "T"),
                threaded(email("t2", &["a"], Some(300), false), "T"),
                threaded(email("t3", &["h"], Some(400), false), "T"),
                email("lone1", &["a"], Some(200), false),
                email("lone2", &["a"], Some(50), true),
            ],
        )
        .unwrap();
    let list = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    let rows: Vec<(String, u32, u32)> = list
        .iter()
        .map(|c| (c.latest.subject.clone().unwrap(), c.count, c.unread))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("Subject t2".into(), 2, 1),
            ("Subject lone1".into(), 1, 1),
            ("Subject lone2".into(), 1, 0),
        ]
    );
    let paged = store.conversations_in_mailbox(inbox, 1, 1).unwrap();
    assert_eq!(paged[0].latest.subject.as_deref(), Some("Subject lone1"));
}

fn flagged(mut e: EmailSummary) -> EmailSummary {
    e.keywords.insert(Keyword::new(Keyword::FLAGGED));
    e
}

/// Three accounts for the unified views (card ux-38, D50): the first with
/// every role, the second with an Inbox, a folder and Deleted Items, the
/// third (left out of the views below) with an Inbox only.
fn unified_accounts<S: Store>(store: &S) -> (AccountId, AccountId, AccountId) {
    let a = account(store);
    let b = account(store);
    let c = account(store);
    store
        .replace_mailboxes(
            a,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                mailbox("j", "Junk", Some(MailboxRole::Junk)),
                mailbox("s", "Sent", Some(MailboxRole::Sent)),
                mailbox("t", "Deleted Items", Some(MailboxRole::Trash)),
                mailbox("d", "Drafts", Some(MailboxRole::Drafts)),
            ],
        )
        .unwrap();
    store
        .replace_mailboxes(
            b,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                mailbox("t", "Deleted Items", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    store
        .replace_mailboxes(c, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    (a, b, c)
}

fn view_rows(list: &[nomailer_core::model::ViewEmail]) -> Vec<(AccountId, String)> {
    list.iter()
        .map(|r| (r.account, r.email.subject.clone().unwrap_or_default()))
        .collect()
}

/// Search scope (card ux-42, slice 6, D68): the core's search of several
/// accounts asks the store per account and merges the results. Filters
/// only, since the in-memory store indexes no text.
pub fn search_scope_merges_accounts_newest_first<S: Store>(store: &S) {
    use nomailer_core::search::{LOCAL_LIMIT, SearchTarget, local_in};
    let (a, b, c) = unified_accounts(store);
    let folder = |account, name: &str| {
        store
            .mailboxes(account)
            .unwrap()
            .into_iter()
            .find(|m| m.name == name)
            .unwrap()
            .id
    };
    store
        .upsert_emails(
            a,
            &[
                email("a1", &["a"], Some(100), false),
                email("a2", &["a"], Some(300), true),
                email("a3", &["h"], Some(250), false),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            b,
            &[
                email("b1", &["a"], Some(200), false),
                email("b2", &["a"], None, false),
                email("b3", &["h"], Some(320), false),
            ],
        )
        .unwrap();
    let unread = SearchFilters {
        unread: true,
        ..SearchFilters::default()
    };
    let all = |account| SearchTarget {
        account,
        mailbox: None,
    };
    let rows = |targets: &[SearchTarget], filters: &SearchFilters| {
        view_rows(&local_in(store, targets, "", filters).unwrap())
    };
    let row = |account, id: &str| (account, format!("Subject {id}"));
    // Every folder of both accounts, newest first, undated last.
    let every = vec![
        row(b, "b3"),
        row(a, "a3"),
        row(b, "b1"),
        row(a, "a1"),
        row(b, "b2"),
    ];
    assert_eq!(rows(&[all(a), all(b)], &unread), every);
    // A folder filter cannot narrow several accounts; it is dropped.
    let projects = SearchFilters {
        mailbox: Some(folder(a, "Projects")),
        ..unread.clone()
    };
    assert_eq!(rows(&[all(a), all(b)], &projects), every);
    // One account keeps the Folder filter.
    assert_eq!(rows(&[all(a)], &projects), [row(a, "a3")]);
    // Each target's folder: the Inboxes of both accounts.
    let inboxes = [
        SearchTarget {
            account: a,
            mailbox: Some(folder(a, "Inbox")),
        },
        SearchTarget {
            account: b,
            mailbox: Some(folder(b, "Inbox")),
        },
    ];
    assert_eq!(
        rows(&inboxes, &unread),
        [row(b, "b1"), row(a, "a1"), row(b, "b2")]
    );
    // Neither text nor filters: nothing, as for one account.
    assert!(rows(&[all(a), all(b)], &SearchFilters::default()).is_empty());
    // The merged list is cut to the limit, keeping the newest.
    let many: Vec<_> = (0..210)
        .map(|i| email(&format!("c{i}"), &["a"], Some(1_000 + i), false))
        .collect();
    store.upsert_emails(c, &many).unwrap();
    let merged = rows(&[all(a), all(c)], &unread);
    assert_eq!(merged.len(), LOCAL_LIMIT as usize);
    assert_eq!(merged[0], row(c, "c209"));
    assert!(merged.iter().all(|(account, _)| *account == c));
}

/// `đ` is found by `d` and `đ` by either (card perf-12). A store that keeps
/// no full-text index finds nothing for any of the queries; one that does
/// finds the same for all of them.
pub fn search_treats_d_with_stroke_as_d<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    let mut lease = email("m1", &["a"], Some(200), false);
    lease.subject = Some("Hợp đồng thuê nhà Đà Nẵng".into());
    lease.from = vec![EmailAddress {
        name: Some("Đỗ Đạt".into()),
        email: "dat@example.test".into(),
    }];
    lease.preview = Some("đặt cọc".into());
    let other = email("m2", &["a"], Some(100), false);
    store.upsert_emails(account, &[lease, other]).unwrap();
    let id = store
        .email_by_remote(account, &RemoteEmailId("m1".into()))
        .unwrap()
        .unwrap();
    store
        .set_body_text(id, "ĐIỀU KHOẢN đền bù, đầy đủ")
        .unwrap();
    let find = |text: &str| {
        let found = nomailer_core::search::local(store, account, text, &SearchFilters::default());
        found.unwrap().iter().map(|e| e.id).collect::<Vec<_>>()
    };
    let baseline = find("thue");
    assert!(baseline.is_empty() || baseline == [id]);
    for text in [
        // subject
        "dong",
        "đồng",
        "Đồng",
        "ĐỒNG",
        "DONG",
        "da nang",
        "đà nẵng",
        "Đà",
        // addresses, preview, body
        "do dat",
        "Đỗ",
        "coc",
        "cọc đặt",
        "dieu khoan",
        "đền",
        "den bu",
        "day du",
    ] {
        assert_eq!(find(text), baseline, "{text}");
    }
    assert!(find("dongx").is_empty());
}

pub fn unified_views_select_by_role_and_keyword_across_accounts<S: Store>(store: &S) {
    use nomailer_core::model::UnifiedView;
    let (a, b, c) = unified_accounts(store);
    store
        .upsert_emails(
            a,
            &[
                email("a1", &["a"], Some(100), false),
                flagged(email("a2", &["a"], Some(300), true)),
                flagged(email("a3", &["h"], Some(250), false)),
                flagged(email("a4", &["j"], Some(400), false)),
                email("a5", &["s"], Some(350), false),
                flagged(email("a6", &["t"], Some(360), true)),
                // In two folders, listed once.
                email("a7", &["a", "h"], Some(50), false),
                email("a8", &["d"], Some(370), false),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            b,
            &[
                email("b1", &["a"], Some(200), false),
                email("b2", &["a"], None, true),
                flagged(email("b3", &["h"], Some(320), true)),
                email("b4", &["t"], Some(380), false),
            ],
        )
        .unwrap();
    store
        .upsert_emails(c, &[flagged(email("c1", &["a"], Some(500), false))])
        .unwrap();
    let both = [a, b];
    let page = |view, sort, offset, limit| {
        view_rows(
            &store
                .emails_in_view(view, &both, sort, offset, limit)
                .unwrap(),
        )
    };
    let row = |acc: AccountId, id: &str| (acc, format!("Subject {id}"));
    let newest = ListSort::default();

    // All Inboxes: every Inbox of the accounts given, newest first, an
    // undated email last; the third account is left out.
    assert_eq!(
        page(UnifiedView::AllInboxes, newest, 0, 10),
        vec![
            row(a, "a2"),
            row(b, "b1"),
            row(a, "a1"),
            row(a, "a7"),
            row(b, "b2")
        ]
    );
    assert_eq!(
        page(UnifiedView::AllInboxes, newest, 1, 2),
        vec![row(b, "b1"), row(a, "a1")]
    );
    let oldest = ListSort {
        key: SortKey::Date,
        descending: false,
        ..ListSort::default()
    };
    assert_eq!(
        page(UnifiedView::AllInboxes, oldest, 0, 10),
        vec![
            row(b, "b2"),
            row(a, "a7"),
            row(a, "a1"),
            row(b, "b1"),
            row(a, "a2")
        ]
    );
    let by_subject = ListSort {
        key: SortKey::Subject,
        descending: false,
        ..ListSort::default()
    };
    assert_eq!(
        page(UnifiedView::AllInboxes, by_subject, 2, 2),
        vec![row(a, "a7"), row(b, "b1")]
    );
    let flagged_first = ListSort {
        key: SortKey::Flagged,
        descending: true,
        ..ListSort::default()
    };
    assert_eq!(
        page(UnifiedView::AllInboxes, flagged_first, 0, 1),
        vec![row(a, "a2")]
    );

    // Unread: outside Junk, Deleted Items, Sent and Drafts, in any other
    // folder.
    assert_eq!(
        page(UnifiedView::Unread, newest, 0, 10),
        vec![row(a, "a3"), row(b, "b1"), row(a, "a1"), row(a, "a7")]
    );
    assert_eq!(page(UnifiedView::Unread, newest, 3, 10), vec![row(a, "a7")]);
    assert_eq!(
        page(UnifiedView::Unread, by_subject, 0, 10),
        vec![row(a, "a1"), row(a, "a3"), row(a, "a7"), row(b, "b1")]
    );

    // Flagged: outside Junk and Deleted Items.
    assert_eq!(
        page(UnifiedView::Flagged, newest, 0, 10),
        vec![row(b, "b3"), row(a, "a2"), row(a, "a3")]
    );
    assert_eq!(
        page(UnifiedView::Flagged, oldest, 0, 2),
        vec![row(a, "a3"), row(a, "a2")]
    );

    // A change to the keywords moves an email in and out of a view.
    store
        .upsert_emails(b, &[email("b1", &["a"], Some(200), true)])
        .unwrap();
    assert_eq!(
        page(UnifiedView::Unread, newest, 0, 10),
        vec![row(a, "a3"), row(a, "a1"), row(a, "a7")]
    );

    // Only the accounts given; none lists nothing.
    assert_eq!(
        view_rows(
            &store
                .emails_in_view(UnifiedView::AllInboxes, &[c], newest, 0, 10)
                .unwrap()
        ),
        vec![row(c, "c1")]
    );
    assert!(
        store
            .emails_in_view(UnifiedView::Flagged, &[], newest, 0, 10)
            .unwrap()
            .is_empty()
    );
    // The rows carry the list fields.
    let first = &store
        .emails_in_view(UnifiedView::AllInboxes, &both, newest, 0, 1)
        .unwrap()[0];
    assert_eq!(
        Some(first.email.clone()),
        store.email(first.email.id).unwrap()
    );
}

pub fn all_inboxes_conversations_stay_within_their_account<S: Store>(store: &S) {
    use nomailer_core::unified::conversations_in_all_inboxes;
    let (a, b, c) = unified_accounts(store);
    store
        .upsert_emails(
            a,
            &[
                threaded(email("a1", &["a"], Some(100), false), "T"),
                threaded(email("a7", &["a"], Some(50), true), "T"),
                // In the conversation, but not in the Inbox.
                threaded(email("a3", &["h"], Some(400), false), "T"),
                email("a2", &["a"], Some(300), true),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            b,
            &[
                // The same conversation id in another account is another
                // conversation.
                threaded(email("b1", &["a"], Some(200), false), "T"),
                email("b2", &["a"], None, true),
            ],
        )
        .unwrap();
    store
        .upsert_emails(c, &[email("c1", &["a"], Some(500), false)])
        .unwrap();
    let rows = |offset, limit| -> Vec<(AccountId, String, u32, u32)> {
        conversations_in_all_inboxes(
            store,
            &[a, b],
            ListSort {
                read: ReadFilter::All,
                ..ListSort::default()
            },
            offset,
            limit,
        )
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.account,
                r.conversation.latest.subject.clone().unwrap(),
                r.conversation.count,
                r.conversation.unread,
            )
        })
        .collect()
    };
    let s = |id: &str| format!("Subject {id}");
    assert_eq!(
        rows(0, 10),
        vec![
            (a, s("a2"), 1, 0),
            (b, s("b1"), 1, 1),
            (a, s("a1"), 2, 1),
            (b, s("b2"), 1, 0),
        ]
    );
    assert_eq!(rows(1, 2), vec![(b, s("b1"), 1, 1), (a, s("a1"), 2, 1)]);
    assert!(
        conversations_in_all_inboxes(
            store,
            &[],
            ListSort {
                read: ReadFilter::All,
                ..ListSort::default()
            },
            0,
            10
        )
        .unwrap()
        .is_empty()
    );
}

/// The read-state filter (card ux-20, D57): in a folder with every sort key,
/// paged, and in two unified views, it keeps exactly the emails the same list
/// holds without it, in the same order.
pub fn read_filter_selects_by_seen_in_folders_and_views<S: Store>(store: &S) {
    use nomailer_core::model::UnifiedView;
    let (a, b, _c) = unified_accounts(store);
    let inbox = local(store, a, "a");
    store
        .upsert_emails(
            a,
            &[
                email("r1", &["a"], Some(100), true),
                email("u1", &["a"], Some(200), false),
                flagged(email("r2", &["a"], Some(300), true)),
                flagged(email("u2", &["a"], Some(400), false)),
                email("u3", &["a"], Some(500), false),
                email("r3", &["a"], Some(50), true),
                email("u4", &["a"], None, false),
                // Another folder: never in the Inbox's list.
                email("x1", &["h"], Some(600), false),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            b,
            &[
                flagged(email("b1", &["a"], Some(250), false)),
                flagged(email("b2", &["a"], Some(260), true)),
                email("b3", &["a"], Some(270), true),
            ],
        )
        .unwrap();
    let keys = [
        SortKey::Date,
        SortKey::From,
        SortKey::Subject,
        SortKey::Size,
        SortKey::Flagged,
    ];
    for key in keys {
        for descending in [true, false] {
            let with = |read| ListSort {
                key,
                descending,
                read,
                held: &[],
            };
            let all = store
                .emails_in_mailbox(inbox, with(ReadFilter::All), 0, 100)
                .unwrap();
            assert_eq!(all.len(), 7);
            for (read, keep_unread) in [(ReadFilter::Unread, true), (ReadFilter::Read, false)] {
                let expected: Vec<_> = all
                    .iter()
                    .filter(|e| e.is_unread() == keep_unread)
                    .cloned()
                    .collect();
                assert!(!expected.is_empty());
                let filtered = store.emails_in_mailbox(inbox, with(read), 0, 100).unwrap();
                assert_eq!(filtered, expected, "{key:?} {descending} {read:?}");
                // Pages of one row each read the same rows without overlap.
                let mut paged = Vec::new();
                for offset in 0..=expected.len() as u32 {
                    paged.extend(
                        store
                            .emails_in_mailbox(inbox, with(read), offset, 1)
                            .unwrap(),
                    );
                }
                assert_eq!(paged, expected);
            }
        }
    }

    let both = [a, b];
    let view = |view, read| {
        let sort = ListSort {
            read,
            ..ListSort::default()
        };
        store
            .emails_in_view(view, &both, sort, 0, 100)
            .unwrap()
            .into_iter()
            .map(|r| (r.email.is_unread(), r.email.subject.unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    for v in [UnifiedView::AllInboxes, UnifiedView::Flagged] {
        let all = view(v, ReadFilter::All);
        assert!(all.iter().any(|r| r.0) && all.iter().any(|r| !r.0));
        for (read, keep_unread) in [(ReadFilter::Unread, true), (ReadFilter::Read, false)] {
            let expected: Vec<_> = all.iter().filter(|r| r.0 == keep_unread).cloned().collect();
            assert_eq!(view(v, read), expected, "{v:?} {read:?}");
        }
    }
    // In the Unread view, Read leaves nothing and Unread changes nothing.
    assert!(view(UnifiedView::Unread, ReadFilter::Read).is_empty());
    assert_eq!(
        view(UnifiedView::Unread, ReadFilter::Unread),
        view(UnifiedView::Unread, ReadFilter::All)
    );
}

/// A conversation is unread when any of its emails in the folder is, read
/// when none is; emails of the conversation in other folders do not count,
/// and the row keeps its own counts (card ux-20, D57).
fn pinned(mut e: EmailSummary) -> EmailSummary {
    e.keywords.insert(Keyword::new(nomailer_core::pin::PINNED));
    e
}

/// Pinned emails and conversations are listed before the others of the
/// folder, each part in the list's order, and paging runs over both
/// (card ux-56, D61).
pub fn pinned_emails_and_conversations_come_first<S: Store>(store: &S) {
    let a = account(store);
    store
        .replace_mailboxes(
            a,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Other", None),
            ],
        )
        .unwrap();
    let inbox = local(store, a, "a");
    store
        .upsert_emails(
            a,
            &[
                email("e1", &["a"], Some(100), true),
                pinned(email("e2", &["a"], Some(200), true)),
                email("e3", &["a"], Some(300), false),
                pinned(email("e4", &["a"], Some(150), false)),
                email("e5", &["a"], Some(400), true),
                // Pinned, but in another folder only.
                pinned(email("e6", &["h"], Some(500), true)),
            ],
        )
        .unwrap();
    let list = |sort: ListSort<'_>, offset, limit| -> Vec<String> {
        store
            .emails_in_mailbox(inbox, sort, offset, limit)
            .unwrap()
            .into_iter()
            .map(|e| e.subject.unwrap().replace("Subject ", ""))
            .collect()
    };
    let date = ListSort::default();
    assert_eq!(list(date, 0, 10), ["e2", "e4", "e5", "e3", "e1"]);
    // Pages across the two parts.
    assert_eq!(list(date, 1, 2), ["e4", "e5"]);
    assert_eq!(list(date, 3, 5), ["e3", "e1"]);
    assert!(list(date, 5, 5).is_empty());
    // Oldest first keeps pinned rows first, in that order.
    let oldest = ListSort {
        descending: false,
        ..date
    };
    assert_eq!(list(oldest, 0, 10), ["e4", "e2", "e1", "e3", "e5"]);
    // The read filter applies to both parts.
    let unread = ListSort {
        read: ReadFilter::Unread,
        ..date
    };
    assert_eq!(list(unread, 0, 10), ["e4", "e3"]);
    // Unpinning and pinning by a later update move the rows.
    store
        .upsert_emails(
            a,
            &[
                email("e2", &["a"], Some(200), true),
                pinned(email("e1", &["a"], Some(100), true)),
            ],
        )
        .unwrap();
    assert_eq!(list(date, 0, 10), ["e4", "e1", "e5", "e3", "e2"]);
    // Moving a pinned email into the folder brings its mark along.
    store
        .upsert_emails(a, &[pinned(email("e6", &["a", "h"], Some(500), true))])
        .unwrap();
    assert_eq!(list(date, 0, 2), ["e6", "e4"]);

    // Conversations: pinned when any of their emails in the folder is.
    store
        .upsert_emails(
            a,
            &[
                threaded(email("t1", &["a"], Some(50), true), "T"),
                threaded(pinned(email("t0", &["a"], Some(40), true)), "T"),
                threaded(email("u1", &["a"], Some(600), true), "U"),
                // Pinned in another folder only: not pinned here.
                threaded(pinned(email("u0", &["h"], Some(10), true)), "U"),
            ],
        )
        .unwrap();
    let conversations = |offset, limit| -> Vec<String> {
        store
            .conversations_by_read(inbox, ReadFilter::All, offset, limit)
            .unwrap()
            .into_iter()
            .map(|c| c.latest.subject.unwrap().replace("Subject ", ""))
            .collect()
    };
    assert_eq!(
        conversations(0, 20),
        ["e6", "e4", "e1", "t1", "u1", "e5", "e3", "e2"]
    );
    assert_eq!(conversations(2, 3), ["e1", "t1", "u1"]);
}

/// An email of the conversation sort test (card ux-19, D69).
fn conversation_mail(
    id: &str,
    at: i64,
    sender: &str,
    subject: &str,
    size: u64,
    flag: bool,
) -> EmailSummary {
    let mut e = email(id, &["a"], Some(at), true);
    e.from = vec![EmailAddress {
        name: Some(sender.into()),
        email: format!("{}@example.test", sender.to_ascii_lowercase()),
    }];
    e.subject = Some(subject.into());
    // The test names rows by their preview.
    e.preview = Some(id.into());
    e.size = size;
    if flag {
        e.keywords.insert(Keyword::new(Keyword::FLAGGED));
    }
    e
}

/// Conversations sort by every key of the message list, in both
/// directions, each key read from the row's own email: the newest of the
/// conversation in the folder (card ux-19, D69). Pages neither overlap nor
/// leave gaps; the read filter, pinned conversations and All Inboxes follow
/// the same order.
pub fn conversations_sort_by_their_newest_email<S: Store>(store: &S) {
    use nomailer_core::unified::conversations_in_all_inboxes;
    let (a, b, _) = unified_accounts(store);
    let inbox = local(store, a, "a");
    // The older email of each conversation would sort it elsewhere: another
    // sender, subject and size, and in T the only flag.
    let mut t_old = threaded(
        conversation_mail("t_old", 100, "Zed", "Apple", 9000, true),
        "T",
    );
    t_old.keywords.remove(&Keyword::new(Keyword::SEEN));
    store
        .upsert_emails(
            a,
            &[
                t_old,
                threaded(
                    conversation_mail("t_new", 500, "Amy", "Re: Mango", 10, false),
                    "T",
                ),
                threaded(
                    conversation_mail("u_old", 200, "Beth", "Zulu", 50, false),
                    "U",
                ),
                threaded(
                    conversation_mail("u_new", 300, "Yan", "Kiwi", 500, true),
                    "U",
                ),
                conversation_mail("l1", 400, "Mia", "Banana", 200, false),
                conversation_mail("l2", 250, "mia", "Fwd: Cherry", 200, true),
            ],
        )
        .unwrap();
    let list = |sort: ListSort<'_>, offset, limit| -> Vec<(String, u64)> {
        store
            .conversations_sorted(inbox, sort, offset, limit)
            .unwrap()
            .into_iter()
            .map(|c| (c.latest.preview.unwrap_or_default(), c.size))
            .collect()
    };
    let ids = |sort: ListSort<'_>| -> Vec<String> {
        list(sort, 0, 20).into_iter().map(|(id, _)| id).collect()
    };
    let by = |key, descending| ListSort {
        key,
        descending,
        ..ListSort::default()
    };
    let expected: [(SortKey, [&str; 4]); 5] = [
        (SortKey::Date, ["t_new", "l1", "u_new", "l2"]),
        // Mia and mia tie; the newer comes first when descending.
        (SortKey::From, ["u_new", "l1", "l2", "t_new"]),
        // Base subjects: Banana, Cherry, Kiwi, Mango.
        (SortKey::Subject, ["t_new", "u_new", "l2", "l1"]),
        (SortKey::Size, ["u_new", "l1", "l2", "t_new"]),
        // The newest email's flag: T is not flagged although t_old is.
        (SortKey::Flagged, ["u_new", "l2", "t_new", "l1"]),
    ];
    for (key, descending_order) in expected {
        assert_eq!(ids(by(key, true)), descending_order, "{key:?} descending");
        let mut ascending_order = descending_order.to_vec();
        ascending_order.reverse();
        assert_eq!(ids(by(key, false)), ascending_order, "{key:?} ascending");
        for descending in [true, false] {
            let all = ids(by(key, descending));
            for size in 1..=3u32 {
                let mut paged = Vec::new();
                let mut offset = 0;
                loop {
                    let rows = list(by(key, descending), offset, size);
                    if rows.is_empty() {
                        break;
                    }
                    offset += u32::try_from(rows.len()).unwrap();
                    paged.extend(rows.into_iter().map(|(id, _)| id));
                }
                assert_eq!(paged, all, "{key:?} {descending} in pages of {size}");
            }
        }
    }
    // A row carries its own email's size, not the conversation's.
    assert!(list(by(SortKey::Size, true), 0, 20).contains(&("t_new".into(), 10)));
    // The read filter keeps the order: only T has an unread email.
    let unread = ListSort {
        read: ReadFilter::Unread,
        ..by(SortKey::From, false)
    };
    assert_eq!(ids(unread), ["t_new"]);
    // All Inboxes merges the accounts' Inboxes by the same key.
    store
        .upsert_emails(
            b,
            &[conversation_mail(
                "b1",
                600,
                "Bob",
                "Re: Apricot",
                300,
                false,
            )],
        )
        .unwrap();
    let all_inboxes = |sort: ListSort<'_>, offset, limit| -> Vec<(AccountId, String)> {
        conversations_in_all_inboxes(store, &[a, b], sort, offset, limit)
            .unwrap()
            .into_iter()
            .map(|r| {
                (
                    r.account,
                    r.conversation.latest.preview.clone().unwrap_or_default(),
                )
            })
            .collect()
    };
    let s = |id: &str| id.to_string();
    assert_eq!(
        all_inboxes(by(SortKey::From, false), 0, 10),
        [
            (a, s("t_new")),
            (b, s("b1")),
            (a, s("l2")),
            (a, s("l1")),
            (a, s("u_new"))
        ]
    );
    assert_eq!(
        all_inboxes(by(SortKey::Size, true), 1, 2),
        [(b, s("b1")), (a, s("l1"))]
    );
    assert_eq!(
        all_inboxes(by(SortKey::Subject, false), 0, 2),
        [(b, s("b1")), (a, s("l1"))]
    );
    // A pinned conversation comes first in any order.
    let mut l1 = conversation_mail("l1", 400, "Mia", "Banana", 200, false);
    l1.keywords.insert(Keyword::new(nomailer_core::pin::PINNED));
    store.upsert_emails(a, &[l1]).unwrap();
    assert_eq!(
        ids(by(SortKey::From, false)),
        ["l1", "t_new", "l2", "u_new"]
    );
    assert_eq!(
        ids(by(SortKey::Size, false)),
        ["l1", "t_new", "l2", "u_new"]
    );
}

/// Held emails pass the read-state condition of a list and no other (card
/// ux-132, D114): they keep their place and paging, and leave with their
/// folder.
pub fn held_emails_stay_in_lists_by_read_state<S: Store>(store: &S) {
    use nomailer_core::model::UnifiedView;
    use nomailer_core::unified::conversations_in_all_inboxes;
    let (a, b, _c) = unified_accounts(store);
    let inbox = local(store, a, "a");
    let projects = local(store, a, "h");
    let seen = |ids: &[(&str, i64, bool)]| -> Vec<EmailSummary> {
        ids.iter()
            .map(|(id, at, seen)| email(id, &["a"], Some(*at), *seen))
            .collect()
    };
    store
        .upsert_emails(
            a,
            &seen(&[
                ("u1", 100, false),
                ("h1", 200, true),
                ("r1", 300, true),
                ("u2", 400, false),
                ("h2", 500, true),
            ]),
        )
        .unwrap();
    store
        .upsert_emails(
            a,
            &[
                threaded(email("t1", &["a"], Some(600), true), "T"),
                threaded(email("t2", &["a"], Some(610), true), "T"),
            ],
        )
        .unwrap();
    let id = |remote: &str| store.email_by_remote(a, &rid(remote)).unwrap().unwrap();
    let held = [id("h1"), id("h2"), id("t1")];
    let sort = |read| ListSort {
        read,
        held: &held,
        ..ListSort::default()
    };
    let subjects = |list: Vec<nomailer_core::model::EmailListItem>| -> Vec<String> {
        list.into_iter()
            .map(|e| e.subject.unwrap().replace("Subject ", ""))
            .collect()
    };
    let folder = |read, offset, limit| {
        subjects(
            store
                .emails_in_mailbox(inbox, sort(read), offset, limit)
                .unwrap(),
        )
    };
    assert_eq!(
        folder(ReadFilter::Unread, 0, 10),
        ["t1", "h2", "u2", "h1", "u1"]
    );
    assert_eq!(folder(ReadFilter::Unread, 1, 2), ["h2", "u2"]);
    // Only the read-state filters look at them.
    assert!(folder(ReadFilter::Flagged, 0, 10).is_empty());
    assert_eq!(folder(ReadFilter::All, 0, 10).len(), 7);

    let conversations = |read| -> Vec<(String, u32)> {
        store
            .conversations_sorted(inbox, sort(read), 0, 10)
            .unwrap()
            .into_iter()
            .map(|c| (c.latest.subject.unwrap().replace("Subject ", ""), c.unread))
            .collect()
    };
    // T is listed by its newest email, though an older one is held.
    let kept: Vec<(String, u32)> = [("t2", 0), ("h2", 0), ("u2", 1), ("h1", 0), ("u1", 1)]
        .map(|(s, n)| (s.to_string(), n))
        .to_vec();
    assert_eq!(conversations(ReadFilter::Unread), kept);
    let merged: Vec<_> =
        conversations_in_all_inboxes(store, &[a, b], sort(ReadFilter::Unread), 0, 10)
            .unwrap()
            .into_iter()
            .map(|r| r.conversation.latest.id)
            .collect();
    assert_eq!(merged.len(), kept.len());

    let view = |v, read| -> Vec<(String, Vec<MailboxId>)> {
        store
            .emails_in_view(v, &[a, b], sort(read), 0, 10)
            .unwrap()
            .into_iter()
            .map(|r| {
                (
                    r.email.subject.unwrap().replace("Subject ", ""),
                    r.mailboxes,
                )
            })
            .collect()
    };
    let names = |rows: Vec<(String, Vec<MailboxId>)>| -> Vec<String> {
        rows.into_iter().map(|r| r.0).collect()
    };
    let expected = ["t1", "h2", "u2", "h1", "u1"];
    assert_eq!(names(view(UnifiedView::Unread, ReadFilter::All)), expected);
    assert_eq!(
        names(view(UnifiedView::AllInboxes, ReadFilter::Unread)),
        expected
    );
    assert!(view(UnifiedView::Flagged, ReadFilter::All).is_empty());

    // Moved: out of the folder; the Unread view says where it is now.
    // Deleted: out of both. Gone: never listed.
    store
        .upsert_emails(
            a,
            &[
                email("h1", &["h"], Some(200), true),
                email("h2", &["t"], Some(500), true),
            ],
        )
        .unwrap();
    assert_eq!(folder(ReadFilter::Unread, 0, 10), ["t1", "u2", "u1"]);
    let rows = view(UnifiedView::Unread, ReadFilter::All);
    assert!(rows.contains(&("h1".to_string(), vec![projects])));
    assert_eq!(names(rows), ["t1", "u2", "h1", "u1"]);
    store.remove_emails(a, &[rid("t1"), rid("t2")]).unwrap();
    assert_eq!(folder(ReadFilter::Unread, 0, 10), ["u2", "u1"]);

    // Under Read, a held email is one marked unread.
    let marked = [id("u2")];
    let read = ListSort {
        read: ReadFilter::Read,
        held: &marked,
        ..ListSort::default()
    };
    assert_eq!(
        subjects(store.emails_in_mailbox(inbox, read, 0, 10).unwrap()),
        ["u2", "r1"]
    );
    let conversations = store.conversations_sorted(inbox, read, 0, 10).unwrap();
    assert_eq!(conversations.len(), 2);

    // A search for unread mail lists them too, within its other filters.
    let search = |held: Vec<EmailId>| {
        subjects(
            store
                .search_emails(
                    a,
                    None,
                    &SearchFilters {
                        mailbox: Some(inbox),
                        unread: true,
                        held,
                        ..SearchFilters::default()
                    },
                    10,
                )
                .unwrap(),
        )
    };
    assert_eq!(search(vec![id("r1"), id("h1")]), ["u2", "r1", "u1"]);
    assert_eq!(search(Vec::new()), ["u2", "u1"]);
}

pub fn read_filter_selects_conversations_by_any_unread<S: Store>(store: &S) {
    use nomailer_core::unified::conversations_in_all_inboxes;
    let (a, b, _c) = unified_accounts(store);
    let inbox = local(store, a, "a");
    store
        .upsert_emails(
            a,
            &[
                // Mixed: unread.
                threaded(email("m1", &["a"], Some(100), true), "M"),
                threaded(email("m2", &["a"], Some(300), true), "M"),
                threaded(email("m3", &["a"], Some(200), false), "M"),
                // All read.
                threaded(email("k1", &["a"], Some(110), true), "K"),
                threaded(email("k2", &["a"], Some(310), true), "K"),
                // Read here; the unread email is in another folder.
                threaded(email("o1", &["a"], Some(120), true), "O"),
                threaded(email("o2", &["h"], Some(320), false), "O"),
                // Single emails.
                email("lone-u", &["a"], Some(130), false),
                email("lone-r", &["a"], Some(330), true),
            ],
        )
        .unwrap();
    let ids = |read, offset, limit| -> Vec<(String, u32, u32)> {
        store
            .conversations_by_read(inbox, read, offset, limit)
            .unwrap()
            .into_iter()
            .map(|c| (c.latest.subject.unwrap(), c.count, c.unread))
            .collect()
    };
    let s = |id: &str| format!("Subject {id}");
    let all = ids(ReadFilter::All, 0, 100);
    assert_eq!(all.len(), 5);
    assert_eq!(
        ids(ReadFilter::Unread, 0, 100),
        vec![(s("m2"), 3, 1), (s("lone-u"), 1, 1)]
    );
    assert_eq!(
        ids(ReadFilter::Read, 0, 100),
        vec![(s("lone-r"), 1, 0), (s("k2"), 2, 0), (s("o1"), 1, 0)]
    );
    // Every conversation is in exactly one of the two.
    let mut both = ids(ReadFilter::Unread, 0, 100);
    both.extend(ids(ReadFilter::Read, 0, 100));
    both.sort();
    let mut expected = all;
    expected.sort();
    assert_eq!(both, expected);
    // Paging counts filtered rows.
    assert_eq!(ids(ReadFilter::Read, 1, 1), vec![(s("k2"), 2, 0)]);
    assert!(ids(ReadFilter::Read, 3, 5).is_empty());
    // Unfiltered calls still work through the provided method.
    assert_eq!(
        store.conversations_in_mailbox(inbox, 0, 100).unwrap().len(),
        5
    );

    // All Inboxes merges the filtered pages of each Inbox.
    store
        .upsert_emails(
            b,
            &[
                email("bu", &["a"], Some(250), false),
                email("br", &["a"], Some(260), true),
            ],
        )
        .unwrap();
    let merged = |read| -> Vec<String> {
        conversations_in_all_inboxes(
            store,
            &[a, b],
            ListSort {
                read,
                ..ListSort::default()
            },
            0,
            100,
        )
        .unwrap()
        .into_iter()
        .map(|r| r.conversation.latest.subject.unwrap())
        .collect()
    };
    assert_eq!(
        merged(ReadFilter::Unread),
        vec![s("m2"), s("bu"), s("lone-u")]
    );
    assert_eq!(merged(ReadFilter::Read).len(), 4);
}

fn addressed(mut e: EmailSummary, to: &[&str], cc: &[&str]) -> EmailSummary {
    let list = |l: &[&str]| {
        l.iter()
            .map(|a| EmailAddress {
                name: None,
                email: (*a).into(),
            })
            .collect()
    };
    e.to = list(to);
    e.cc = list(cc);
    e
}

fn attached(mut e: EmailSummary) -> EmailSummary {
    e.has_attachment = true;
    e
}

/// The Flagged, To me and Has attachments choices of the list filter (card
/// ux-20, D57): each keeps exactly the emails the unfiltered list holds that
/// satisfy it, in the same order, paged, in a folder, in a unified view and
/// as conversations (a conversation matches when any of its emails in the
/// folder does). "To me" reads the sign-in address, the identities (also a
/// whole-domain one) and a shared account's owner, in To or Cc, without
/// regard to case.
pub fn list_filters_select_flagged_to_me_and_attachments<S: Store>(store: &S) {
    use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
    use nomailer_core::model::UnifiedView;
    use nomailer_core::unified::conversations_in_all_inboxes;
    let (a, b, _c) = unified_accounts(store);
    let inbox = local(store, a, "a");
    store
        .replace_identities(
            a,
            &[
                RemoteIdentity {
                    id: RemoteIdentityId("i1".into()),
                    name: None,
                    email: "Alias@Example.test".into(),
                    text_signature: String::new(),
                    html_signature: String::new(),
                },
                RemoteIdentity {
                    id: RemoteIdentityId("i2".into()),
                    name: None,
                    email: "*@catchall.example.test".into(),
                    text_signature: String::new(),
                    html_signature: String::new(),
                },
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            a,
            &[
                addressed(
                    email("t-to", &["a"], Some(100), true),
                    &["alice@example.test"],
                    &[],
                ),
                addressed(
                    attached(email("t-cc", &["a"], Some(200), false)),
                    &["list@example.org"],
                    &["ALICE@example.test"],
                ),
                addressed(
                    flagged(email("t-alias", &["a"], Some(300), true)),
                    &["alias@example.test"],
                    &[],
                ),
                addressed(
                    email("t-domain", &["a"], Some(400), false),
                    &[],
                    &["any@catchall.example.test"],
                ),
                // Not addressed to the account: a similar address, another
                // domain, and no recipients at all.
                addressed(
                    attached(email("n-near", &["a"], Some(500), false)),
                    &["xalice@example.test", "alice@example.test.org"],
                    &["x@other.example.test"],
                ),
                addressed(flagged(email("n-none", &["a"], Some(600), true)), &[], &[]),
                // Another folder: never in the Inbox's list.
                addressed(
                    email("x1", &["h"], Some(700), false),
                    &["alice@example.test"],
                    &[],
                ),
            ],
        )
        .unwrap();
    // The second account is signed in as the same address, so its mail
    // matches by the sign-in name alone.
    store
        .upsert_emails(
            b,
            &[
                addressed(
                    email("b-me", &["a"], Some(250), false),
                    &["alice@example.test"],
                    &[],
                ),
                addressed(
                    flagged(attached(email("b-own", &["a"], Some(260), true))),
                    &["alice@example.test"],
                    &[],
                ),
            ],
        )
        .unwrap();
    let b_name = store
        .accounts()
        .unwrap()
        .into_iter()
        .find(|x| x.id == b)
        .unwrap()
        .username;
    assert_eq!(b_name, "alice@example.test");

    let predicate = |read: ReadFilter, e: &nomailer_core::model::EmailListItem| match read {
        ReadFilter::Flagged => e.is_flagged(),
        ReadFilter::HasAttachment => e.has_attachment,
        ReadFilter::ToMe => e
            .subject
            .as_deref()
            .is_some_and(|s| s.starts_with("Subject t-")),
        _ => unreachable!(),
    };
    for key in [
        SortKey::Date,
        SortKey::From,
        SortKey::Subject,
        SortKey::Size,
        SortKey::Flagged,
    ] {
        for descending in [true, false] {
            let with = |read| ListSort {
                key,
                descending,
                read,
                held: &[],
            };
            let all = store
                .emails_in_mailbox(inbox, with(ReadFilter::All), 0, 100)
                .unwrap();
            assert_eq!(all.len(), 6);
            for read in [
                ReadFilter::Flagged,
                ReadFilter::ToMe,
                ReadFilter::HasAttachment,
            ] {
                let expected: Vec<_> = all.iter().filter(|e| predicate(read, e)).cloned().collect();
                assert!(!expected.is_empty() && expected.len() < all.len());
                let filtered = store.emails_in_mailbox(inbox, with(read), 0, 100).unwrap();
                assert_eq!(filtered, expected, "{key:?} {descending} {read:?}");
                let mut paged = Vec::new();
                for offset in 0..=expected.len() as u32 {
                    paged.extend(
                        store
                            .emails_in_mailbox(inbox, with(read), offset, 1)
                            .unwrap(),
                    );
                }
                assert_eq!(paged, expected);
            }
        }
    }
    let subjects = |read| -> Vec<String> {
        store
            .emails_in_mailbox(
                inbox,
                ListSort {
                    read,
                    ..ListSort::default()
                },
                0,
                100,
            )
            .unwrap()
            .into_iter()
            .map(|e| e.subject.unwrap().replace("Subject ", ""))
            .collect()
    };
    assert_eq!(
        subjects(ReadFilter::ToMe),
        ["t-domain", "t-alias", "t-cc", "t-to"]
    );
    assert_eq!(subjects(ReadFilter::HasAttachment), ["n-near", "t-cc"]);
    assert_eq!(subjects(ReadFilter::Flagged), ["n-none", "t-alias"]);

    // Unified views apply each email's own account's addresses.
    let both = [a, b];
    let view = |v, read| -> Vec<String> {
        store
            .emails_in_view(
                v,
                &both,
                ListSort {
                    read,
                    ..ListSort::default()
                },
                0,
                100,
            )
            .unwrap()
            .into_iter()
            .map(|r| r.email.subject.unwrap().replace("Subject ", ""))
            .collect()
    };
    assert_eq!(
        view(UnifiedView::AllInboxes, ReadFilter::ToMe),
        ["t-domain", "t-alias", "b-own", "b-me", "t-cc", "t-to"]
    );
    assert_eq!(
        view(UnifiedView::AllInboxes, ReadFilter::HasAttachment),
        ["n-near", "b-own", "t-cc"]
    );
    assert_eq!(
        view(UnifiedView::Flagged, ReadFilter::HasAttachment),
        ["b-own"]
    );
    assert_eq!(
        view(UnifiedView::Unread, ReadFilter::Flagged),
        Vec::<String>::new()
    );

    // Conversations: a conversation matches when any of its emails in the
    // folder does; the row and the counts stay the conversation's own.
    store
        .upsert_emails(
            a,
            &[
                addressed(
                    threaded(email("c1", &["a"], Some(1000), true), "C"),
                    &[],
                    &[],
                ),
                addressed(
                    flagged(threaded(email("c2", &["a"], Some(2000), true), "C")),
                    &[],
                    &["alice@example.test"],
                ),
                // The flagged email is in another folder: no match here.
                threaded(email("d1", &["a"], Some(1100), true), "D"),
                threaded(flagged(email("d2", &["h"], Some(2100), true)), "D"),
            ],
        )
        .unwrap();
    let conversations = |read| -> Vec<(String, u32)> {
        store
            .conversations_by_read(inbox, read, 0, 100)
            .unwrap()
            .into_iter()
            .map(|c| (c.latest.subject.unwrap().replace("Subject ", ""), c.count))
            .collect()
    };
    assert_eq!(conversations(ReadFilter::All).len(), 8);
    let flagged_rows = conversations(ReadFilter::Flagged);
    assert!(flagged_rows.contains(&("c2".into(), 2)));
    assert!(!flagged_rows.iter().any(|r| r.0.starts_with('d')));
    assert_eq!(flagged_rows.len(), 3);
    let to_me = conversations(ReadFilter::ToMe);
    assert!(to_me.contains(&("c2".into(), 2)));
    assert_eq!(to_me.len(), 5);
    assert_eq!(conversations(ReadFilter::HasAttachment).len(), 2);
    // Paging counts filtered rows, and All Inboxes merges them.
    assert_eq!(
        store
            .conversations_by_read(inbox, ReadFilter::ToMe, 1, 1)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        conversations_in_all_inboxes(
            store,
            &[a, b],
            ListSort {
                read: ReadFilter::HasAttachment,
                ..ListSort::default()
            },
            0,
            100
        )
        .unwrap()
        .len(),
        3
    );
}

/// The fields the message list needs for Sent and Drafts and the paperclip
/// (cards ux-15, ux-18): the recipients, whether the message has a file
/// attached, whether the email is in a Sent or Drafts folder, and for a
/// conversation row whether any of its emails in the folder has a file.
pub fn list_rows_carry_recipients_attachments_and_sent_or_drafts<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("s", "Sent", Some(MailboxRole::Sent)),
                mailbox("d", "Drafts", Some(MailboxRole::Drafts)),
                mailbox("h", "Projects", None),
            ],
        )
        .unwrap();
    let inbox = local(store, account, "a");
    let sent = local(store, account, "s");
    let mut to_two = email("sent1", &["s"], Some(100), true);
    to_two.to = vec![
        EmailAddress {
            name: Some("Ann Lee".into()),
            email: "ann@example.test".into(),
        },
        EmailAddress {
            name: None,
            email: "bob@example.test".into(),
        },
    ];
    to_two.has_attachment = true;
    let plain = email("in1", &["a"], Some(90), false);
    // In a plain folder and in Drafts at once (invariant 6).
    let both = email("draft1", &["h", "d"], Some(80), false);
    // A conversation whose newest email in the Inbox has no file but an
    // older one has; a third email with a file is in another folder only.
    let old = threaded(email("t1", &["a"], Some(10), true), "T");
    let mut older_file = threaded(email("t0", &["a"], Some(5), true), "T");
    older_file.has_attachment = true;
    let newest = threaded(email("t2", &["a"], Some(20), false), "T");
    let mut elsewhere = threaded(email("u0", &["h"], Some(5), true), "U");
    elsewhere.has_attachment = true;
    let alone = threaded(email("u1", &["a"], Some(30), true), "U");
    store
        .upsert_emails(
            account,
            &[
                to_two, plain, both, old, older_file, newest, elsewhere, alone,
            ],
        )
        .unwrap();

    let rows = store
        .emails_in_mailbox(sent, ListSort::default(), 0, 10)
        .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        row.to
            .iter()
            .map(|a| (a.name.as_deref(), a.email.as_str()))
            .collect::<Vec<_>>(),
        [
            (Some("Ann Lee"), "ann@example.test"),
            (None, "bob@example.test")
        ]
    );
    assert!(row.has_attachment);
    assert!(row.in_sent_or_drafts);

    let by_remote = store
        .emails_by_remote(account, &[rid("in1"), rid("draft1"), rid("sent1")])
        .unwrap();
    let flags: Vec<(bool, bool)> = by_remote
        .iter()
        .map(|e| (e.has_attachment, e.in_sent_or_drafts))
        .collect();
    assert_eq!(flags, [(false, false), (false, true), (true, true)]);
    let single = store.email(by_remote[1].id).unwrap().unwrap();
    assert!(single.in_sent_or_drafts && single.to.is_empty());

    let conversations = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    let rows: Vec<(String, u32, bool)> = conversations
        .iter()
        .map(|c| (c.latest.subject.clone().unwrap(), c.count, c.has_attachment))
        .collect();
    assert_eq!(
        rows,
        [
            ("Subject in1".into(), 1, false),
            ("Subject u1".into(), 1, false),
            ("Subject t2".into(), 3, true),
        ]
    );
    assert!(!conversations[2].latest.has_attachment);

    // Moved out of Sent: no longer listed with its recipients.
    let mut moved = email("sent1", &["a"], Some(100), true);
    moved.has_attachment = true;
    store.upsert_emails(account, &[moved]).unwrap();
    let row = store
        .emails_by_remote(account, &[rid("sent1")])
        .unwrap()
        .remove(0);
    assert!(!row.in_sent_or_drafts);
    assert!(row.has_attachment);

    // Set from a downloaded message (POP3).
    let plain = store
        .emails_by_remote(account, &[rid("in1")])
        .unwrap()
        .remove(0);
    store.set_has_attachment(plain.id, true).unwrap();
    assert!(store.email(plain.id).unwrap().unwrap().has_attachment);
    store.set_has_attachment(plain.id, false).unwrap();
    assert!(!store.email(plain.id).unwrap().unwrap().has_attachment);
    store
        .set_has_attachment(nomailer_core::model::EmailId(-1), true)
        .unwrap();
}

/// Importance (card ux-21, D67): the list rows carry what the summary said
/// (also on a conversation row and after an update), and storing a message
/// sets it from the message's own header, for a row listed without it.
pub fn importance_is_kept_listed_and_learned_from_the_stored_message<S: Store>(store: &S) {
    use nomailer_core::importance::Importance;
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let mut high = email("hi", &["a"], Some(300), false);
    high.importance = Importance::High;
    let mut low = email("lo", &["a"], Some(200), false);
    low.importance = Importance::Low;
    let plain = email("no", &["a"], Some(100), false);
    store.upsert_emails(account, &[high, low, plain]).unwrap();
    let levels = |store: &S| -> Vec<Importance> {
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .iter()
            .map(|e| e.importance)
            .collect()
    };
    assert_eq!(
        levels(store),
        [Importance::High, Importance::Low, Importance::Normal]
    );
    let row = |store: &S, id: &str| {
        store
            .emails_by_remote(account, &[rid(id)])
            .unwrap()
            .remove(0)
    };
    assert_eq!(row(store, "lo").importance, Importance::Low);

    // A later listing replaces it.
    let mut changed = email("no", &["a"], Some(100), false);
    changed.importance = Importance::High;
    store.upsert_emails(account, &[changed]).unwrap();
    assert_eq!(row(store, "no").importance, Importance::High);

    // A conversation row shows its newest message's level.
    let mut newest = threaded(email("c2", &["a"], Some(900), false), "t1");
    newest.importance = Importance::Low;
    let oldest = threaded(email("c1", &["a"], Some(800), false), "t1");
    store.upsert_emails(account, &[oldest, newest]).unwrap();
    let conversations = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    assert_eq!(conversations[0].latest.importance, Importance::Low);

    // The stored message is the authority: a row stored without importance
    // learns it from the header, and loses it when the header has none.
    let id = row(store, "c1").id;
    store
        .set_raw_body(id, b"Importance: high\r\nSubject: x\r\n\r\nBody", 1)
        .unwrap();
    assert_eq!(row(store, "c1").importance, Importance::High);
    store
        .set_raw_body(id, b"X-Priority: 5\r\nSubject: x\r\n\r\nBody", 1)
        .unwrap();
    assert_eq!(row(store, "c1").importance, Importance::Low);
    store
        .set_raw_body(id, b"Subject: x\r\n\r\nBody", 1)
        .unwrap();
    assert_eq!(row(store, "c1").importance, Importance::Normal);
}

/// A draft keeps the importance chosen in the composer through saves and
/// reads (card ux-21, D67).
pub fn drafts_keep_their_importance<S: Store>(store: &S) {
    use nomailer_core::importance::Importance;
    let account = account(store);
    let mut new = new_draft(account, "imp@example.test");
    new.content.importance = Importance::High;
    let id = store.create_draft(&new).unwrap();
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.importance,
        Importance::High
    );
    let mut content = content("Hello");
    content.importance = Importance::Low;
    assert!(store.save_draft(id, &content, 20).unwrap());
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.importance,
        Importance::Low
    );
    content.importance = Importance::Normal;
    assert!(store.save_draft(id, &content, 30).unwrap());
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.importance,
        Importance::Normal
    );
}

/// A draft written in plain text stays so (card ux-97, D96).
pub fn drafts_keep_plain_text<S: Store>(store: &S) {
    let account = account(store);
    let mut new = new_draft(account, "plain@example.test");
    new.content.plain_text = true;
    let id = store.create_draft(&new).unwrap();
    assert!(store.draft(id).unwrap().unwrap().content.plain_text);
    let mut content = content("Hello");
    assert!(store.save_draft(id, &content, 20).unwrap());
    assert!(!store.draft(id).unwrap().unwrap().content.plain_text);
    content.plain_text = true;
    assert!(store.save_draft(id, &content, 30).unwrap());
    assert!(store.draft(id).unwrap().unwrap().content.plain_text);
}

/// A draft keeps the sensitivity it is sent with (card ux-97, D96).
pub fn drafts_keep_their_sensitivity<S: Store>(store: &S) {
    use nomailer_core::sensitivity::Sensitivity;
    let account = account(store);
    let mut new = new_draft(account, "sensitive@example.test");
    new.content.sensitivity = Sensitivity::Private;
    let id = store.create_draft(&new).unwrap();
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.sensitivity,
        Sensitivity::Private
    );
    let mut content = content("Hello");
    content.sensitivity = Sensitivity::Confidential;
    assert!(store.save_draft(id, &content, 20).unwrap());
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.sensitivity,
        Sensitivity::Confidential
    );
    content.sensitivity = Sensitivity::Normal;
    assert!(store.save_draft(id, &content, 30).unwrap());
    assert_eq!(
        store.draft(id).unwrap().unwrap().content.sensitivity,
        Sensitivity::Normal
    );
}

/// The order and grouping of a folder's lists follow each email's date
/// through ties, missing dates, moves between folders and a changed date
/// (card p1-exit-01: the SQLite store reads them from an index).
pub fn folder_lists_follow_dates_through_moves_and_updates<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let folder = local(store, account, "h");
    store
        .upsert_emails(
            account,
            &[
                threaded(email("t1", &["a"], Some(100), true), "T"),
                threaded(email("t2", &["a"], Some(300), false), "T"),
                // Same date as t2, stored later: newer by local id.
                threaded(email("t3", &["a"], Some(300), true), "T"),
                // Undated: older than any dated email.
                threaded(email("tu", &["a"], None, false), "T"),
                email("lone", &["a"], Some(200), false),
                email("undated", &["a"], None, true),
            ],
        )
        .unwrap();
    let rows = |mailbox| -> Vec<(String, u32, u32)> {
        store
            .conversations_in_mailbox(mailbox, 0, 10)
            .unwrap()
            .iter()
            .map(|c| (c.latest.subject.clone().unwrap(), c.count, c.unread))
            .collect()
    };
    assert_eq!(
        rows(inbox),
        vec![
            ("Subject t3".into(), 4, 2),
            ("Subject lone".into(), 1, 1),
            ("Subject undated".into(), 1, 0),
        ]
    );
    assert_eq!(
        subjects(
            &store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
                .unwrap()
        ),
        [
            "Subject t3",
            "Subject t2",
            "Subject lone",
            "Subject t1",
            // Both undated: the later stored first.
            "Subject undated",
            "Subject tu"
        ]
    );
    // Moved to the other folder: each folder groups only its own emails.
    let to_folder = EmailChange::Mailboxes {
        remove: vec![RemoteMailboxId("a".into())],
        add: RemoteMailboxId("h".into()),
        replace: true,
    };
    assert!(
        store
            .apply_email_change(account, &rid("t3"), &to_folder)
            .unwrap()
    );
    assert_eq!(rows(inbox)[0], ("Subject t2".into(), 3, 2));
    assert_eq!(rows(folder), vec![("Subject t3".into(), 1, 0)]);
    // A changed date moves the email in every list it is in.
    let mut later = email("lone", &["a"], Some(500), false);
    later.subject = Some("Subject lone".into());
    store.upsert_emails(account, &[later]).unwrap();
    assert_eq!(rows(inbox)[0], ("Subject lone".into(), 1, 1));
    assert_eq!(
        subjects(
            &store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
                .unwrap()
        ),
        ["Subject lone"]
    );
    // Pages of conversations neither repeat nor skip a group.
    let paged: Vec<String> = (0..3)
        .flat_map(|i| store.conversations_in_mailbox(inbox, i, 1).unwrap())
        .map(|c| c.latest.subject.unwrap())
        .collect();
    assert_eq!(paged, ["Subject lone", "Subject t2", "Subject undated"]);
}

pub fn conversation_of_spans_mailboxes<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                threaded(email("t1", &["a"], Some(100), true), "T"),
                threaded(email("t2", &["h"], Some(300), false), "T"),
                email("lone", &["a"], Some(200), false),
            ],
        )
        .unwrap();
    let ids = store
        .emails_by_remote(account, &[rid("t2"), rid("lone")])
        .unwrap();
    let thread = store.conversation_of(ids[0].id).unwrap();
    assert_eq!(subjects(&thread), ["Subject t1", "Subject t2"]);
    let lone = store.conversation_of(ids[1].id).unwrap();
    assert_eq!(subjects(&lone), ["Subject lone"]);
}

pub fn emails_without_thread_are_listed<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("a1", &["a"], Some(100), true),
                threaded(email("a2", &["a"], Some(200), true), "T"),
                email("a3", &["a"], Some(300), true),
            ],
        )
        .unwrap();
    assert_eq!(
        store.emails_without_thread(account, 10).unwrap(),
        vec![rid("a3"), rid("a1")]
    );
    assert_eq!(
        store.emails_without_thread(account, 1).unwrap(),
        vec![rid("a3")]
    );
}

pub fn raw_bodies_are_kept<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(account, &[email("e1", &["a"], Some(1), true)])
        .unwrap();
    let id = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
    assert!(store.raw_body(id).unwrap().is_none());
    store.set_raw_body(id, b"first", 0).unwrap();
    store.set_raw_body(id, b"second", 0).unwrap();
    assert_eq!(store.raw_body(id).unwrap().as_deref(), Some(&b"second"[..]));
    store.set_body_text(id, "second").unwrap();
}

/// "Show images" on one message is remembered for that message only, survives
/// a refresh of the email from the server and goes with the email.
pub fn shown_images_are_remembered_per_email<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["a"], Some(2), true),
            ],
        )
        .unwrap();
    let ids = store
        .emails_by_remote(account, &[rid("e1"), rid("e2")])
        .unwrap();
    let (first, second) = (ids[0].id, ids[1].id);
    assert!(!store.images_shown(first).unwrap());
    store.show_images(first).unwrap();
    store.show_images(first).unwrap();
    assert!(store.images_shown(first).unwrap());
    assert!(!store.images_shown(second).unwrap());
    store
        .upsert_emails(account, &[email("e1", &["a"], Some(1), false)])
        .unwrap();
    assert!(store.images_shown(first).unwrap());
    store.remove_emails(account, &[rid("e1")]).unwrap();
    assert!(!store.images_shown(first).unwrap());
}

/// The emails the body prefetch asks for (card ux-35, D49): without a
/// body, within the size, received since the time given, in at least one
/// folder that is not skipped, newest first, of the account only.
pub fn emails_without_body_follow_the_query<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                mailbox("j", "Junk", Some(MailboxRole::Junk)),
                mailbox("t", "Deleted Items", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    let mut big = email("e5", &["a"], Some(50), false);
    big.size = 5_000;
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(10), false),
                email("e2", &["h"], Some(20), false),
                email("e3", &["j"], Some(30), false),
                email("e4", &["t", "a"], Some(40), false),
                big,
                email("e6", &["a"], None, false),
                email("e7", &["a"], Some(60), false),
            ],
        )
        .unwrap();
    let other = account_named(store, "bob@example.test");
    store
        .replace_mailboxes(other, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(other, &[email("e8", &["a"], Some(70), false)])
        .unwrap();
    let id = |remote: &str| {
        store
            .email_by_remote(account, &rid(remote))
            .unwrap()
            .unwrap()
    };
    store.set_raw_body(id("e7"), b"raw", 1).unwrap();
    let query = |since: Option<i64>, limit: u32| {
        store
            .emails_without_body(
                account,
                &BodyQuery {
                    received_since: since,
                    skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
                    max_size: 1_000,
                    limit,
                    mailbox: None,
                },
            )
            .unwrap()
            .into_iter()
            .map(|c| {
                assert_eq!(c.size, 100);
                c.email
            })
            .collect::<Vec<_>>()
    };
    // e3 is only in Junk, e5 is too big, e7 has its body, e8 is another
    // account's; e4 is in Deleted Items and the Inbox.
    assert_eq!(query(None, 10), [id("e4"), id("e2"), id("e1"), id("e6")]);
    // An email without a time is left out once a time is asked for.
    assert_eq!(query(Some(15), 10), [id("e4"), id("e2")]);
    assert_eq!(query(None, 1), [id("e4")]);
    let candidate = store
        .emails_without_body(
            account,
            &BodyQuery {
                received_since: Some(40),
                skip_roles: Vec::new(),
                max_size: 1_000,
                limit: 10,
                mailbox: None,
            },
        )
        .unwrap();
    assert_eq!(candidate.len(), 1);
    assert_eq!(candidate[0].received_at, Some(40));
    // One folder only (the recent mail of the Inbox, card perf-07): e4 is
    // in the Inbox and Deleted Items, e2 only in Projects.
    let inbox = local(store, account, "a");
    let in_inbox: Vec<_> = store
        .emails_without_body(
            account,
            &BodyQuery {
                received_since: Some(15),
                skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
                max_size: 1_000,
                limit: 10,
                mailbox: Some(inbox),
            },
        )
        .unwrap()
        .into_iter()
        .map(|c| c.email)
        .collect();
    assert_eq!(in_inbox, [id("e4")]);
}

/// A batch of bodies is stored with its search text as the single calls
/// store them (card perf-07, D109); the SQLite store does it in one
/// transaction.
pub fn a_batch_of_bodies_is_stored_whole<S: Store>(store: &S) {
    use nomailer_core::shell::persistence::BodyWrite;
    let account = account(store);
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                email("b1", &["a"], Some(10), false),
                email("b2", &["a"], Some(20), false),
            ],
        )
        .unwrap();
    let id = |remote: &str| {
        store
            .email_by_remote(account, &rid(remote))
            .unwrap()
            .unwrap()
    };
    let (b1, b2) = (id("b1"), id("b2"));
    store
        .set_raw_bodies(
            &[
                BodyWrite {
                    email: b1,
                    raw: b"Subject: one\r\n\r\nfirst",
                    text: "first",
                },
                BodyWrite {
                    email: b2,
                    raw: b"Subject: two\r\n\r\nsecond",
                    text: "second",
                },
            ],
            30,
        )
        .unwrap();
    assert_eq!(
        store.raw_body(b1).unwrap().as_deref(),
        Some(&b"Subject: one\r\n\r\nfirst"[..])
    );
    assert!(store.raw_body(b2).unwrap().is_some());
    assert_eq!(store.body_usage(account).unwrap(), 21 + 22);
    store.set_raw_bodies(&[], 31).unwrap();
}

fn account_named<S: Store>(store: &S, name: &str) -> AccountId {
    store
        .create_account(&NewAccount {
            name: name.into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: name.into(),
        })
        .unwrap()
}

fn linked_account<S: Store>(store: &S, parent: AccountId) -> AccountId {
    store
        .replace_linked_accounts(
            parent,
            &[nomailer_core::model::LinkedAccount {
                remote_account: "c".into(),
                name: "Team".into(),
                owner_email: None,
            }],
        )
        .unwrap()[0]
}

/// The body window and limit live on the parent; a linked account reads
/// and writes its parent's; a new window or limit clears the cut (D49).
pub fn body_policy_is_kept_on_the_parent<S: Store>(store: &S) {
    let parent = account(store);
    let linked = linked_account(store, parent);
    assert_eq!(store.body_policy(parent).unwrap(), BodyPolicy::default());
    assert_eq!(
        BodyPolicy::default(),
        BodyPolicy {
            window_months: 3,
            cache_mb: 2048,
            cut: None,
            speed: DownloadSpeed::Standard,
        }
    );
    store.set_body_cut(linked, Some(500)).unwrap();
    assert_eq!(store.body_policy(parent).unwrap().cut, Some(500));
    // The speed (card perf-07) lives on the parent too and keeps the cut.
    store
        .set_download_speed(linked, DownloadSpeed::Fast)
        .unwrap();
    assert_eq!(
        store.body_policy(parent).unwrap().speed,
        DownloadSpeed::Fast
    );
    assert_eq!(store.body_policy(parent).unwrap().cut, Some(500));
    store.set_body_policy(linked, 12, 512).unwrap();
    let expected = BodyPolicy {
        window_months: 12,
        cache_mb: 512,
        cut: None,
        speed: DownloadSpeed::Fast,
    };
    assert_eq!(store.body_policy(parent).unwrap(), expected);
    assert_eq!(store.body_policy(linked).unwrap(), expected);
    // Another account keeps its own.
    let other = account_named(store, "bob@example.test");
    assert_eq!(store.body_policy(other).unwrap(), BodyPolicy::default());
}

/// Eviction (D49): first outside the window, least recently opened first
/// (never opened counts as opened when fetched), across the account and its
/// linked accounts; then inside the window, oldest received first and only
/// before the given time; never Drafts or emails with a queued change; down
/// to the target and no further.
pub fn eviction_follows_the_designed_order<S: Store>(store: &S) {
    let parent = account(store);
    store
        .replace_mailboxes(
            parent,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("d", "Drafts", Some(MailboxRole::Drafts)),
            ],
        )
        .unwrap();
    let linked = linked_account(store, parent);
    store
        .replace_mailboxes(linked, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    // (id, account, folder, received, fetched, opened)
    type Row<'a> = (&'a str, AccountId, &'a str, Option<i64>, i64, Option<i64>);
    let rows: [Row; 10] = [
        ("o1", parent, "a", Some(10), 100, None),
        ("o2", parent, "a", Some(20), 50, Some(300)),
        ("o3", parent, "a", Some(30), 200, None),
        ("o4", parent, "a", None, 400, None),
        ("l1", linked, "a", Some(15), 150, None),
        ("i1", parent, "a", Some(1_100), 10, None),
        ("i2", parent, "a", Some(1_200), 10, None),
        ("i3", parent, "a", Some(1_300), 10, None),
        ("d1", parent, "d", Some(5), 1, None),
        ("k1", parent, "a", Some(6), 1, None),
    ];
    let mut ids = std::collections::HashMap::new();
    for (remote, account, folder, received, fetched, opened) in rows {
        store
            .upsert_emails(account, &[email(remote, &[folder], received, false)])
            .unwrap();
        let id = store
            .email_by_remote(account, &rid(remote))
            .unwrap()
            .unwrap();
        store.set_raw_body(id, &[b'x'; 100], fetched).unwrap();
        if let Some(at) = opened {
            store.set_body_opened(id, at).unwrap();
        }
        ids.insert(remote, id);
    }
    let has = |remote: &str| store.raw_body(ids[remote]).unwrap().is_some();
    let keep = [ids["k1"]];
    let evict = |target: u64, before: Option<i64>| {
        store
            .evict_bodies(
                linked,
                &Eviction {
                    target,
                    window_start: Some(1_000),
                    in_window_before: before,
                    keep: &keep,
                },
            )
            .unwrap()
    };
    assert_eq!(store.body_usage(parent).unwrap(), 1_000);
    assert_eq!(store.body_usage(linked).unwrap(), 1_000);

    let r = evict(1_000, None);
    assert_eq!((r.count, r.freed, r.usage), (0, 0, 1_000));

    let r = evict(700, Some(1_250));
    assert_eq!((r.count, r.freed, r.usage), (3, 300, 700));
    assert_eq!(r.newest_in_window, None);
    assert!(!has("o1") && !has("l1") && !has("o3"));
    assert!(has("o2") && has("o4"));

    let r = evict(200, Some(1_250));
    assert_eq!((r.count, r.usage), (4, 300));
    assert_eq!(r.newest_in_window, Some(1_200));
    assert!(!has("o2") && !has("o4") && !has("i1") && !has("i2"));
    assert!(has("i3"), "received after the time given");

    let r = evict(0, None);
    assert_eq!((r.count, r.usage), (1, 200));
    assert!(!has("i3"));
    assert!(has("d1") && has("k1"), "Drafts and queued changes stay");
    assert_eq!(store.body_usage(parent).unwrap(), 200);

    // A body fetched again counts as never opened, fetched now.
    store.set_raw_body(ids["o1"], &[b'x'; 50], 2_000).unwrap();
    assert_eq!(store.body_usage(parent).unwrap(), 250);
}

pub fn email_changes_adjust_counts<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    store
        .upsert_emails(account, &[email("e1", &["a"], Some(1), false)])
        .unwrap();
    let counts = |m| {
        let m = store.mailbox(m).unwrap().unwrap();
        (m.total, m.unread)
    };
    let seen = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: true,
    };
    assert!(
        store
            .apply_email_change(account, &rid("e1"), &seen)
            .unwrap()
    );
    assert!(
        !store
            .apply_email_change(account, &rid("nope"), &seen)
            .unwrap()
    );
    assert_eq!(counts(inbox), (Some(10), Some(4)));
    let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
    assert!(!store.email(e1).unwrap().unwrap().is_unread());
    let unseen = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: false,
    };
    store
        .apply_email_change(account, &rid("e1"), &unseen)
        .unwrap();
    let to_projects = EmailChange::Mailboxes {
        remove: vec![RemoteMailboxId("a".into())],
        add: RemoteMailboxId("h".into()),
        replace: false,
    };
    store
        .apply_email_change(account, &rid("e1"), &to_projects)
        .unwrap();
    assert_eq!(counts(inbox), (Some(9), Some(4)));
    assert_eq!(counts(projects), (Some(11), Some(6)));
    assert_eq!(
        store.email_mailboxes(e1).unwrap(),
        vec![RemoteMailboxId("h".into())]
    );
    assert!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .is_empty()
    );
    store
        .apply_email_change(account, &rid("e1"), &EmailChange::Destroy)
        .unwrap();
    assert_eq!(counts(projects), (Some(10), Some(5)));
    assert!(store.email(e1).unwrap().is_none());
}

pub fn queued_keyword_changes_replace_waiting_ones<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), false),
                email("e2", &["a"], Some(2), false),
            ],
        )
        .unwrap();
    let keyword = |name: &str, set| EmailChange::Keyword {
        keyword: Keyword::new(name),
        set,
    };
    let seen = |set| keyword(Keyword::SEEN, set);
    assert!(
        store
            .queue_email_change(account, &rid("e1"), &seen(true), 10)
            .unwrap()
    );
    assert!(
        store
            .queue_email_change(account, &rid("e2"), &seen(true), 10)
            .unwrap()
    );
    assert!(
        store
            .queue_email_change(account, &rid("e1"), &keyword(Keyword::FLAGGED, true), 10)
            .unwrap()
    );
    assert!(
        store
            .queue_email_change(account, &rid("e1"), &seen(false), 20)
            .unwrap()
    );
    assert!(
        !store
            .queue_email_change(account, &rid("nope"), &seen(true), 20)
            .unwrap()
    );
    let kinds: Vec<OperationKind> = store
        .operations(account)
        .unwrap()
        .into_iter()
        .map(|o| o.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            OperationKind::ChangeEmail {
                email: rid("e2"),
                change: seen(true)
            },
            OperationKind::ChangeEmail {
                email: rid("e1"),
                change: keyword(Keyword::FLAGGED, true)
            },
            OperationKind::ChangeEmail {
                email: rid("e1"),
                change: seen(false)
            },
        ]
    );
    let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].clone();
    assert!(e1.is_unread() && e1.is_flagged());
}

pub fn operations_move_through_their_states<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), false),
                email("e2", &["a"], Some(2), false),
            ],
        )
        .unwrap();
    let change = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::FLAGGED),
        set: true,
    };
    store
        .queue_email_change(account, &rid("e1"), &change, 100)
        .unwrap();
    store
        .queue_email_change(account, &rid("e2"), &change, 200)
        .unwrap();
    assert_eq!(store.next_due().unwrap(), Some(100));
    let due = store.due_operations(150).unwrap();
    assert_eq!(due.len(), 1);
    let first = due[0].id;
    assert!(store.begin_attempt(first).unwrap());
    assert!(!store.begin_attempt(first).unwrap());
    store.reset_in_flight().unwrap();
    assert!(store.begin_attempt(first).unwrap());
    store.defer_operation(first, 500, "Waiting.").unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops[0].state, OperationState::Pending);
    assert_eq!(ops[0].attempts, 2);
    assert_eq!(ops[0].last_error.as_deref(), Some("Waiting."));
    store.wake_operations(account, 300).unwrap();
    assert_eq!(store.due_operations(300).unwrap().len(), 2);
    let second = ops[1].id;
    store.fail_operation(second, "Refused.").unwrap();
    assert_eq!(store.due_operations(1000).unwrap().len(), 1);
    assert_eq!(store.next_due().unwrap(), Some(300));
    store.finish_operation(first).unwrap();
    let left = store.operations(account).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].state, OperationState::Failed);
    assert_eq!(store.next_due().unwrap(), None);
}

fn identity(id: &str, email: &str, signature: &str) -> RemoteIdentity {
    RemoteIdentity {
        id: RemoteIdentityId(id.into()),
        name: Some("Alice".into()),
        email: email.into(),
        text_signature: signature.into(),
        html_signature: String::new(),
    }
}

fn new_draft(account: AccountId, message_id: &str) -> NewDraft {
    NewDraft {
        account,
        message_id: message_id.into(),
        content: DraftContent {
            subject: "Hello".into(),
            ..DraftContent::default()
        },
        quote: None,
        in_reply_to: Vec::new(),
        references: Vec::new(),
        source: None,
        now: 10,
    }
}

fn content(subject: &str) -> DraftContent {
    DraftContent {
        subject: subject.into(),
        body_html: "<p>Hi</p>".into(),
        ..DraftContent::default()
    }
}

fn kinds<S: Store>(store: &S, account: AccountId) -> Vec<String> {
    store
        .operations(account)
        .unwrap()
        .iter()
        .map(|o| match &o.kind {
            OperationKind::SaveDraft(_) => "save".to_owned(),
            OperationKind::Send(_) => "send".to_owned(),
            OperationKind::DiscardDraft { .. } => "discard".to_owned(),
            OperationKind::SetSignature { .. } => "signature".to_owned(),
            _ => "other".to_owned(),
        })
        .collect()
}

pub fn identities_keep_server_order_and_drop_with_the_server<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_identities(
            account,
            &[
                identity("i1", "a@example.test", ""),
                identity("i2", "b@example.test", ""),
            ],
        )
        .unwrap();
    let first = store.identities(account).unwrap();
    assert_eq!(first.len(), 2);
    // The server now lists a new identity in front; known ones keep their
    // local ids.
    store
        .replace_identities(
            account,
            &[
                identity("i3", "c@example.test", ""),
                identity("i2", "b@example.test", ""),
            ],
        )
        .unwrap();
    let second = store.identities(account).unwrap();
    let emails: Vec<_> = second.iter().map(|i| i.email.as_str()).collect();
    assert_eq!(emails, ["c@example.test", "b@example.test"]);
    assert_eq!(second[1].id, first[1].id);
    // A draft keeps its content when its identity goes.
    let gone = second[0].id;
    let mut new = new_draft(account, "d1@example.test");
    new.content.identity = Some(gone);
    let draft = store.create_draft(&new).unwrap();
    store
        .replace_identities(account, &[identity("i2", "b@example.test", "")])
        .unwrap();
    assert_eq!(store.identities(account).unwrap().len(), 1);
    assert_eq!(store.draft(draft).unwrap().unwrap().content.identity, None);
}

fn template_item(account: AccountId, uid: &str, name: &str) -> nomailer_core::templates::Template {
    use nomailer_core::templates::{Template, TemplateId, TemplateKind};
    Template {
        id: TemplateId(0),
        account,
        uid: uid.to_owned(),
        kind: TemplateKind::Template,
        name: name.to_owned(),
        subject: "Subject".to_owned(),
        html: "<p>Body</p>".to_owned(),
        to: vec![EmailAddress {
            name: Some("Ann".to_owned()),
            email: "ann@example.test".to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        trigger: None,
        remote_id: None,
        updated: 10,
    }
}

pub fn templates_are_stored_queued_replaced_and_deleted<S: Store>(store: &S) {
    use nomailer_core::templates::TemplateKind;
    let account = account(store);
    let id = store
        .queue_template(&template_item(account, "u1", "Beta"), 1)
        .unwrap();
    let mut quick = template_item(account, "u2", "alpha");
    quick.kind = TemplateKind::QuickText;
    quick.trigger = Some(";a".to_owned());
    store.queue_template(&quick, 2).unwrap();
    // Templates before quick text, each by name without regard to case.
    let list = store.templates(account).unwrap();
    assert_eq!(
        list.iter().map(|t| t.uid.as_str()).collect::<Vec<_>>(),
        ["u1", "u2"]
    );
    assert_eq!(list[0].to[0].email, "ann@example.test");
    assert_eq!(list[1].trigger.as_deref(), Some(";a"));
    assert_eq!(
        store.template_by_uid(account, "u1").unwrap().unwrap().id,
        id
    );
    assert_eq!(kinds(store, account), ["other", "other"]);
    // A second save of the same item replaces the row and the waiting save.
    let mut edited = template_item(account, "u1", "Beta 2");
    edited.updated = 20;
    assert_eq!(store.queue_template(&edited, 3).unwrap(), id);
    assert_eq!(store.templates(account).unwrap().len(), 2);
    assert_eq!(store.template(id).unwrap().unwrap().name, "Beta 2");
    let saves: Vec<_> = store
        .operations(account)
        .unwrap()
        .into_iter()
        .filter(|o| o.kind == OperationKind::SaveTemplate(id))
        .collect();
    assert_eq!(saves.len(), 1);
    // The server copy is recorded; deleting then queues its removal.
    store
        .set_template_remote(id, Some(&RemoteEmailId("e1".to_owned())))
        .unwrap();
    store.queue_template_delete(id, 4).unwrap();
    assert!(store.template(id).unwrap().is_none());
    let ops = store.operations(account).unwrap();
    assert!(
        !ops.iter()
            .any(|o| o.kind == OperationKind::SaveTemplate(id))
    );
    assert!(ops.iter().any(|o| o.kind
        == OperationKind::DeleteTemplate {
            remote: RemoteEmailId("e1".to_owned())
        }));
    // An item that never reached the server queues no removal.
    let other = store.template_by_uid(account, "u2").unwrap().unwrap().id;
    let before = store.operations(account).unwrap().len();
    store.queue_template_delete(other, 5).unwrap();
    assert_eq!(store.operations(account).unwrap().len(), before - 1);
    // Deleting twice is harmless.
    store.queue_template_delete(other, 6).unwrap();
}

pub fn templates_follow_the_server_without_losing_waiting_edits<S: Store>(store: &S) {
    let account = account(store);
    let mut item = template_item(account, "u1", "From server");
    item.remote_id = Some(RemoteEmailId("e1".to_owned()));
    let id = store.save_template_row(&item).unwrap();
    // A row read from the server queues nothing.
    assert!(store.operations(account).unwrap().is_empty());
    item.name = "Newer".to_owned();
    assert_eq!(store.save_template_row(&item).unwrap(), id);
    assert_eq!(store.template(id).unwrap().unwrap().name, "Newer");
    store.remove_template_row(id).unwrap();
    assert!(store.templates(account).unwrap().is_empty());
}

pub fn templates_go_with_their_account<S: Store>(store: &S) {
    let account = account(store);
    store
        .queue_template(&template_item(account, "u1", "One"), 1)
        .unwrap();
    store.delete_account(account).unwrap();
    assert!(store.templates(account).unwrap().is_empty());
}

pub fn signature_saves_replace_each_other_and_survive_a_refresh<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_identities(account, &[identity("i1", "a@example.test", "server")])
        .unwrap();
    let id = store.identities(account).unwrap()[0].id;
    assert!(store.queue_signature(id, "one", "<p>one</p>", 1).unwrap());
    assert!(store.queue_signature(id, "two", "<p>two</p>", 2).unwrap());
    assert_eq!(kinds(store, account), ["signature"]);
    let stored = &store.identities(account).unwrap()[0];
    assert_eq!(stored.text_signature, "two");
    assert_eq!(stored.html_signature, "<p>two</p>");
    // A refresh while the save waits keeps what the user wrote.
    store
        .replace_identities(account, &[identity("i1", "a@example.test", "server")])
        .unwrap();
    assert_eq!(store.identities(account).unwrap()[0].text_signature, "two");
    let op = store.operations(account).unwrap()[0].id;
    store.finish_operation(op).unwrap();
    store
        .replace_identities(account, &[identity("i1", "a@example.test", "server")])
        .unwrap();
    assert_eq!(
        store.identities(account).unwrap()[0].text_signature,
        "server"
    );
    assert!(
        !store
            .queue_signature(IdentityId(9999), "x", "x", 3)
            .unwrap()
    );
}

pub fn reply_signatures_are_local_and_survive_a_refresh<S: Store>(store: &S) {
    let account = account(store);
    store
        .replace_identities(
            account,
            &[
                identity("i1", "a@example.test", "server"),
                identity("i2", "b@example.test", ""),
            ],
        )
        .unwrap();
    let ids: Vec<IdentityId> = store
        .identities(account)
        .unwrap()
        .iter()
        .map(|i| i.id)
        .collect();
    assert_eq!(store.identities(account).unwrap()[0].reply_signature, None);
    let own = ReplySignature::Own {
        text: "Short".into(),
        html: "<p>Short</p>".into(),
    };
    assert!(store.set_reply_signature(ids[0], &own).unwrap());
    assert!(
        store
            .set_reply_signature(ids[1], &ReplySignature::NoSignature)
            .unwrap()
    );
    // Local: nothing is queued.
    assert!(store.operations(account).unwrap().is_empty());
    store
        .replace_identities(
            account,
            &[
                identity("i1", "a@example.test", "changed"),
                identity("i2", "b@example.test", ""),
            ],
        )
        .unwrap();
    let stored = store.identities(account).unwrap();
    assert_eq!(stored[0].reply_signature, Some(own));
    assert_eq!(stored[0].text_signature, "changed");
    assert_eq!(stored[1].reply_signature, Some(ReplySignature::NoSignature));
    assert!(
        store
            .set_reply_signature(ids[0], &ReplySignature::SameAsNew)
            .unwrap()
    );
    assert_eq!(
        store.identities(account).unwrap()[0].reply_signature,
        Some(ReplySignature::SameAsNew)
    );
    assert!(
        !store
            .set_reply_signature(IdentityId(9999), &ReplySignature::SameAsNew)
            .unwrap()
    );
}

pub fn local_signatures_show_while_the_server_keeps_their_version<S: Store>(store: &S) {
    let account = account(store);
    let server = |html: &str| RemoteIdentity {
        html_signature: html.into(),
        ..identity("i1", "a@example.test", "")
    };
    store
        .replace_identities(account, &[server("<p>Alice</p>")])
        .unwrap();
    let id = store.identities(account).unwrap()[0].id;
    let local = LocalSignature {
        text: "Logo\nAlice".into(),
        html: "<p><img src=\"data:image/png;base64,AAAA\" alt=\"Logo\">Alice</p>".into(),
        server_html: "<p>Alice</p>".into(),
    };
    assert!(store.set_local_signature(id, Some(&local)).unwrap());
    let shown = &store.identities(account).unwrap()[0];
    assert_eq!(shown.html_signature, local.html);
    assert_eq!(shown.text_signature, local.text);
    // The server's signature changes: it wins.
    store
        .replace_identities(account, &[server("<p>Other</p>")])
        .unwrap();
    assert_eq!(
        store.identities(account).unwrap()[0].html_signature,
        "<p>Other</p>"
    );
    // Back to the version sent: the local copy shows again.
    store
        .replace_identities(account, &[server("<p>Alice</p>")])
        .unwrap();
    assert_eq!(
        store.identities(account).unwrap()[0].html_signature,
        local.html
    );
    assert!(store.set_local_signature(id, None).unwrap());
    assert_eq!(
        store.identities(account).unwrap()[0].html_signature,
        "<p>Alice</p>"
    );
    assert!(
        !store
            .set_local_signature(IdentityId(9999), Some(&local))
            .unwrap()
    );
    // Removing the identity takes its local copy with it.
    store.set_local_signature(id, Some(&local)).unwrap();
    store.replace_identities(account, &[]).unwrap();
    store
        .replace_identities(account, &[server("<p>Alice</p>")])
        .unwrap();
    assert_eq!(
        store.identities(account).unwrap()[0].html_signature,
        "<p>Alice</p>"
    );
}

pub fn auto_reply_saves_replace_each_other<S: Store>(store: &S) {
    let account = account(store);
    store.set_auto_replies_support(account, true).unwrap();
    let settings = |text: &str| AutoReplySettings {
        enabled: true,
        text: Some(text.into()),
        ..AutoReplySettings::default()
    };
    assert!(
        store
            .queue_auto_replies(account, &settings("one"), 1)
            .unwrap()
    );
    assert!(
        store
            .queue_auto_replies(account, &settings("two"), 2)
            .unwrap()
    );
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].kind, OperationKind::SetAutoReplies(settings("two")));
    let stored = store.auto_replies(account).unwrap().unwrap();
    assert!(stored.supported);
    assert_eq!(stored.settings, settings("two"));
    // A failed save is replaced too.
    store.fail_operation(ops[0].id, "refused").unwrap();
    assert!(
        store
            .queue_auto_replies(account, &settings("three"), 3)
            .unwrap()
    );
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].state, OperationState::Pending);
    assert!(
        !store
            .queue_auto_replies(AccountId(9999), &settings("x"), 4)
            .unwrap()
    );
}

fn rules_save(script: &str, text: &str) -> RulesSave {
    RulesSave {
        script: script.into(),
        active_before: Some(script.into()),
        activate: false,
        expected: Some("keep;\r\n".into()),
        base: "keep;\r\n".into(),
        edit: RulesEdit {
            rows: vec![Row::Keep {
                block: 0,
                enabled: true,
            }],
            blocked: None,
        },
        text: text.into(),
        legacy: None,
    }
}

pub fn rule_saves_replace_each_other_and_keep_the_server_support<S: Store>(store: &S) {
    let account = account(store);
    let extensions = vec!["fileinto".to_owned()];
    store
        .replace_rules(account, true, &extensions, ".", &RulesScript::None)
        .unwrap();
    assert!(
        store
            .queue_rules(account, &rules_save("roundcube", "one"), 1)
            .unwrap()
    );
    assert!(
        store
            .queue_rules(account, &rules_save("roundcube", "two"), 2)
            .unwrap()
    );
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(
        ops[0].kind,
        OperationKind::SetRules {
            save: Box::new(rules_save("roundcube", "two")),
        }
    );
    let stored = store.rules(account).unwrap().unwrap();
    assert!(stored.supported);
    assert_eq!(stored.extensions, extensions);
    // The separator the server reported survives a save (card p5-08).
    assert_eq!(stored.folder_separator, ".");
    // The saved text is the script shown, as the active one.
    assert_eq!(
        stored.script,
        RulesScript::Script {
            name: "roundcube".into(),
            text: "two".into(),
            active: true,
        }
    );
    assert!(
        !store
            .queue_rules(AccountId(9999), &rules_save("x", "x"), 3)
            .unwrap()
    );
}

pub fn rules_scripts_keep_their_state<S: Store>(store: &S) {
    let account = account(store);
    for script in [
        RulesScript::None,
        RulesScript::Script {
            name: "nomailer-rules".into(),
            text: "keep;\r\n".into(),
            active: false,
        },
        RulesScript::Script {
            name: "roundcube".into(),
            text: "# rule:[\u{e9}]\r\nkeep;\r\n".into(),
            active: true,
        },
        RulesScript::Reserved {
            name: "vacation".into(),
            text: "vacation \"x\";".into(),
            ours: None,
        },
        RulesScript::Reserved {
            name: "vacation".into(),
            text: "vacation \"x\";".into(),
            ours: Some("stop;".into()),
        },
        RulesScript::Local {
            server: None,
            arrival: false,
        },
        RulesScript::Local {
            server: Some(("roundcube".into(), "fileinto \"A\";\r\n".into())),
            arrival: false,
        },
        RulesScript::Local {
            server: None,
            arrival: true,
        },
    ] {
        store
            .replace_rules(account, true, &[], "/", &script)
            .unwrap();
        assert_eq!(store.rules(account).unwrap().unwrap().script, script);
    }
}

/// Rules that run on this computer (card p6-02, D73) live apart from what
/// the server holds: a sync replacing the server state, or a queued server
/// save, never touches them; they go with the account.
pub fn local_rules_are_kept_apart_from_the_server_state<S: Store>(store: &S) {
    let account = account(store);
    let other = self::account(store);
    assert_eq!(store.local_rules(account).unwrap(), None);
    assert!(store.set_local_rules(account, "one").unwrap());
    assert!(
        store
            .set_local_rules(account, "# rule:[\u{e9}]\r\nkeep;\r\n")
            .unwrap()
    );
    assert_eq!(
        store.local_rules(account).unwrap().as_deref(),
        Some("# rule:[\u{e9}]\r\nkeep;\r\n")
    );
    assert_eq!(store.local_rules(other).unwrap(), None);
    // The account changes protocol: the server's rules replace the state.
    store
        .replace_rules(account, true, &[], ".", &RulesScript::None)
        .unwrap();
    assert!(
        store
            .queue_rules(account, &rules_save("roundcube", "two"), 1)
            .unwrap()
    );
    assert_eq!(
        store.local_rules(account).unwrap().as_deref(),
        Some("# rule:[\u{e9}]\r\nkeep;\r\n")
    );
    assert!(!store.set_local_rules(AccountId(9999), "x").unwrap());
    assert_eq!(store.local_rules(AccountId(9999)).unwrap(), None);
    store.delete_account(account).unwrap();
    assert_eq!(store.local_rules(account).unwrap(), None);
}

/// The mark of rules that run on arrival (card p5-14, D82): stored per
/// account, replaced, dropped, and gone with the account.
pub fn the_arrival_mark_is_kept_per_account<S: Store>(store: &S) {
    let account = account(store);
    let other = self::account(store);
    assert_eq!(store.arrival_mark(account).unwrap(), None);
    let first = ArrivalState {
        epoch: "1700000001".into(),
        mark: 41,
        at: 1_800_000_000_000,
    };
    assert!(store.set_arrival_mark(account, Some(&first)).unwrap());
    assert_eq!(store.arrival_mark(account).unwrap(), Some(first.clone()));
    assert_eq!(store.arrival_mark(other).unwrap(), None);
    let next = ArrivalState {
        epoch: "1700000002".into(),
        mark: u64::from(u32::MAX) + 7,
        at: 1_800_000_060_000,
    };
    assert!(store.set_arrival_mark(account, Some(&next)).unwrap());
    assert_eq!(store.arrival_mark(account).unwrap(), Some(next.clone()));
    // A sync of the server's rules state leaves it alone.
    store
        .replace_rules(account, true, &[], "/", &RulesScript::None)
        .unwrap();
    assert_eq!(store.arrival_mark(account).unwrap(), Some(next));
    assert!(store.set_arrival_mark(account, None).unwrap());
    assert_eq!(store.arrival_mark(account).unwrap(), None);
    assert!(
        !store
            .set_arrival_mark(AccountId(9999), Some(&first))
            .unwrap()
    );
    assert!(store.set_arrival_mark(other, Some(&first)).unwrap());
    store.delete_account(other).unwrap();
    assert_eq!(store.arrival_mark(other).unwrap(), None);
}

/// Folders the user made on an account that keeps its folders in the
/// store (card p6-03, D74) survive a sync that lists only the server's.
pub fn folders_made_here_survive_a_replaced_folder_list<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let mut child = mailbox("here:0a", "Orders", None);
    child.parent = Some(RemoteMailboxId("a".into()));
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                child,
            ],
        )
        .unwrap();
    let orders = local(store, account, "here:0a");
    store
        .upsert_emails(account, &[email("e1", &["here:0a"], Some(1), true)])
        .unwrap();
    // The next sync lists the fixed folders only.
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    let kept = store.mailbox(orders).unwrap().unwrap();
    assert_eq!(kept.name, "Orders");
    assert_eq!(kept.parent, Some(RemoteMailboxId("a".into())));
    assert_eq!(
        store
            .emails_in_mailbox(orders, ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        1
    );
    // An ordinary folder the server no longer lists is removed.
    assert!(
        store
            .mailboxes(account)
            .unwrap()
            .iter()
            .all(|m| m.remote_id.0 != "h")
    );
}

/// The mail a deletion of folders for good removes: stored only in them,
/// and in the bounded folder only before the bound (card p6-03, D74).
pub fn mail_only_in_folders_is_listed_for_deletion<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["h"], Some(10), true),
                email("e2", &["h"], Some(30), true),
                email("e3", &["h", "a"], Some(10), true),
                email("e4", &["a"], Some(10), true),
            ],
        )
        .unwrap();
    let ids = |list: Vec<RemoteEmailId>| {
        let mut out: Vec<String> = list.into_iter().map(|e| e.0).collect();
        out.sort();
        out
    };
    let h = [RemoteMailboxId("h".into())];
    assert_eq!(
        ids(store.emails_only_in(projects, &h, None).unwrap()),
        ["e1", "e2"]
    );
    assert_eq!(
        ids(store.emails_only_in(projects, &h, Some(20)).unwrap()),
        ["e1"]
    );
    let both = [RemoteMailboxId("h".into()), RemoteMailboxId("a".into())];
    assert_eq!(
        ids(store.emails_only_in(projects, &both, None).unwrap()),
        ["e1", "e2", "e3"]
    );
    assert_eq!(
        ids(store.emails_only_in(inbox, &h, None).unwrap()),
        Vec::<String>::new()
    );
}

/// A rename that local rules follow stores both in one step (card p6-03,
/// D74).
pub fn a_folder_change_and_local_rules_are_stored_together<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    store.set_local_rules(account, "old").unwrap();
    let change = MailboxChange::Update {
        mailbox: RemoteMailboxId("h".into()),
        name: "Renamed".into(),
        parent: None,
    };
    store
        .queue_mailbox_change_with_rules(account, &change, "new", 5)
        .unwrap();
    assert_eq!(store.local_rules(account).unwrap().as_deref(), Some("new"));
    let h = local(store, account, "h");
    assert_eq!(store.mailbox(h).unwrap().unwrap().name, "Renamed");
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        OperationKind::ChangeMailbox { change: c } if *c == change
    ));
}

pub fn drafts_are_created_saved_and_listed<S: Store>(store: &S) {
    let account = account(store);
    let other = self::account(store);
    let one = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    let two = store
        .create_draft(&new_draft(account, "d2@example.test"))
        .unwrap();
    store
        .create_draft(&new_draft(other, "d3@example.test"))
        .unwrap();
    assert!(
        store
            .create_draft(&new_draft(account, "d1@example.test"))
            .is_err()
    );
    let listed: Vec<_> = store
        .drafts(account)
        .unwrap()
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(listed, [one, two]);
    let d = store.draft(one).unwrap().unwrap();
    assert_eq!(d.status, DraftStatus::Editing);
    assert_eq!(d.updated_at, 10);
    assert!(d.remote_id.is_none() && !d.unconfirmed);
    assert!(store.draft(DraftId(9999)).unwrap().is_none());

    // Saves share one waiting operation, and the stored content is the latest.
    assert!(store.save_draft(one, &content("a"), 20).unwrap());
    assert!(store.save_draft(one, &content("b"), 30).unwrap());
    assert_eq!(kinds(store, account), ["save"]);
    assert_eq!(store.draft(one).unwrap().unwrap().content.subject, "b");
    assert_eq!(store.draft(one).unwrap().unwrap().updated_at, 30);
    assert_eq!(store.next_due().unwrap(), Some(30));
    assert!(!store.save_draft(DraftId(9999), &content("x"), 1).unwrap());

    // A save in flight read older content, so a new save is queued.
    let op = store.operations(account).unwrap()[0].id;
    assert!(store.begin_attempt(op).unwrap());
    assert!(store.save_draft(one, &content("c"), 40).unwrap());
    assert_eq!(kinds(store, account), ["save", "save"]);

    // A failed save is woken by the next save.
    let ops = store.operations(account).unwrap();
    store.finish_operation(ops[0].id).unwrap();
    store.fail_operation(ops[1].id, "Refused.").unwrap();
    assert!(store.save_draft(one, &content("d"), 50).unwrap());
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].state, OperationState::Pending);
    assert_eq!(ops[0].next_attempt_at, 50);

    // What the queue learns about the server copy.
    let checkpoint = WriteCheckpoint("c1".into());
    store
        .set_draft_checkpoint(one, Some(&checkpoint), true)
        .unwrap();
    let d = store.draft(one).unwrap().unwrap();
    assert!(d.unconfirmed);
    assert_eq!(d.checkpoint, Some(checkpoint.clone()));
    assert!(
        store
            .record_draft_saved(one, &rid("e1"), &checkpoint)
            .unwrap()
    );
    let d = store.draft(one).unwrap().unwrap();
    assert_eq!(d.remote_id, Some(rid("e1")));
    assert!(!d.unconfirmed);
    assert!(
        !store
            .record_draft_saved(DraftId(9999), &rid("e1"), &checkpoint)
            .unwrap()
    );
}

pub fn sending_drops_waiting_saves_and_freezes_the_draft<S: Store>(store: &S) {
    let account = account(store);
    let draft = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    store.save_draft(draft, &content("a"), 1).unwrap();
    assert!(store.queue_send(draft, &content("final"), 2, None).unwrap());
    assert_eq!(kinds(store, account), ["send"]);
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(d.status, DraftStatus::Sending);
    assert_eq!(d.content.subject, "final");
    // Frozen: neither a save, a second send nor an attachment is taken.
    assert!(!store.save_draft(draft, &content("late"), 3).unwrap());
    assert!(!store.queue_send(draft, &content("late"), 3, None).unwrap());
    assert!(
        store
            .add_draft_attachment(draft, "a.txt", "text/plain", b"a", 3)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store.draft(draft).unwrap().unwrap().content.subject,
        "final"
    );
    assert_eq!(kinds(store, account), ["send"]);

    // A save already in flight is kept; the send follows it.
    let second = store
        .create_draft(&new_draft(account, "d2@example.test"))
        .unwrap();
    store.save_draft(second, &content("a"), 1).unwrap();
    let save = store
        .operations(account)
        .unwrap()
        .into_iter()
        .find(|o| o.kind.draft() == Some(second))
        .unwrap();
    assert!(store.begin_attempt(save.id).unwrap());
    store.queue_send(second, &content("b"), 2, None).unwrap();
    let mine: Vec<_> = store
        .operations(account)
        .unwrap()
        .into_iter()
        .filter(|o| o.kind.draft() == Some(second))
        .collect();
    assert_eq!(mine.len(), 2);
    assert_eq!(mine[0].state, OperationState::InFlight);
}

pub fn a_scheduled_send_is_held_cancelled_and_purged<S: Store>(store: &S) {
    let account = account(store);
    let draft = store
        .create_draft(&new_draft(account, "s1@example.test"))
        .unwrap();
    assert!(!store.queue_cancel_scheduled(draft, 1).unwrap(), "not held");
    // The release time is kept; undoing a send that waits locally clears it.
    assert!(
        store
            .queue_send(draft, &content("x"), 1, Some(500))
            .unwrap()
    );
    assert_eq!(store.draft(draft).unwrap().unwrap().send_at, Some(500));
    assert!(store.reopen_draft(draft).unwrap());
    assert_eq!(store.draft(draft).unwrap().unwrap().send_at, None);

    // The server accepted it and holds it: the draft stays, frozen.
    assert!(
        store
            .queue_send(draft, &content("x"), 2, Some(500))
            .unwrap()
    );
    let op = store.operations(account).unwrap()[0].id;
    assert!(store.begin_attempt(op).unwrap());
    store.record_send_held(draft, "sub-1").unwrap();
    store.finish_operation(op).unwrap();
    let held = store.draft(draft).unwrap().unwrap();
    assert_eq!(held.held.as_deref(), Some("sub-1"));
    assert_eq!(held.status, DraftStatus::Sending);
    // A held send is not taken back locally.
    assert!(!store.reopen_draft(draft).unwrap());
    // Cancelling is queued once.
    assert!(store.queue_cancel_scheduled(draft, 3).unwrap());
    assert!(store.queue_cancel_scheduled(draft, 4).unwrap());
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(ops[0].kind, OperationKind::CancelScheduled(d) if d == draft));
    // Not purged before its release time.
    assert_eq!(store.purge_released(500).unwrap(), 0);
    // The server cancelled it: the draft is editable, with that copy.
    let copy = RemoteEmailId("m9".into());
    assert!(store.reopen_held(draft, &copy).unwrap());
    let reopened = store.draft(draft).unwrap().unwrap();
    assert_eq!(reopened.status, DraftStatus::Editing);
    assert_eq!((reopened.send_at, reopened.held), (None, None));
    assert_eq!(reopened.remote_id, Some(copy));
    assert!(store.operations(account).unwrap().is_empty());

    // A released message is purged once its time is past.
    assert!(store.save_draft(draft, &content("y"), 5).unwrap());
    assert!(
        store
            .queue_send(draft, &content("y"), 6, Some(900))
            .unwrap()
    );
    store.record_send_held(draft, "sub-2").unwrap();
    assert_eq!(store.purge_released(900).unwrap(), 0);
    assert_eq!(store.purge_released(901).unwrap(), 1);
    assert!(store.draft(draft).unwrap().is_none());
}

pub fn quota_is_stored_per_account<S: Store>(store: &S) {
    let first = account(store);
    let second = store
        .create_account(&NewAccount {
            name: "Other".into(),
            session_url: "https://other.example.test".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Unsupported);
    let quota = QuotaUsage {
        used: 900,
        hard_limit: 1000,
        soft_limit: Some(950),
        warn_limit: None,
    };
    store.set_quota(first, QuotaStatus::Limited(quota)).unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Limited(quota));
    assert_eq!(store.quota(second).unwrap(), QuotaStatus::Unsupported);
    let newer = QuotaUsage { used: 10, ..quota };
    store.set_quota(first, QuotaStatus::Limited(newer)).unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Limited(newer));
    // "No limit" is kept apart from "not reported" (card p5-11, D77), and a
    // limit stored afterwards replaces it.
    store.set_quota(first, QuotaStatus::Unlimited).unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Unlimited);
    assert_eq!(store.quota(second).unwrap(), QuotaStatus::Unsupported);
    store.set_quota(first, QuotaStatus::Limited(quota)).unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Limited(quota));
    store.set_quota(first, QuotaStatus::Unlimited).unwrap();
    store.set_quota(first, QuotaStatus::Unsupported).unwrap();
    assert_eq!(store.quota(first).unwrap(), QuotaStatus::Unsupported);
}

pub fn a_failed_send_can_be_reopened<S: Store>(store: &S) {
    let account = account(store);
    let draft = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    // Nothing queued yet: reopening refuses.
    assert!(!store.reopen_draft(draft).unwrap());
    // A waiting send can be taken back (the Outbox's Edit and Cancel) ...
    store.queue_send(draft, &content("x"), 1, None).unwrap();
    assert!(store.reopen_draft(draft).unwrap());
    assert!(store.operations(account).unwrap().is_empty());
    assert!(store.save_draft(draft, &content("x"), 1).unwrap());
    // ... but not one that is in flight.
    store.queue_send(draft, &content("x"), 1, None).unwrap();
    let op = store.operations(account).unwrap()[0].id;
    assert!(store.begin_attempt(op).unwrap());
    assert!(!store.reopen_draft(draft).unwrap());
    store.defer_operation(op, 9000, "Offline.").unwrap();
    let op = store.operations(account).unwrap()[0].id;
    store.fail_operation(op, "Too large.").unwrap();
    assert!(store.reopen_draft(draft).unwrap());
    assert_eq!(
        store.draft(draft).unwrap().unwrap().status,
        DraftStatus::Editing
    );
    assert!(store.operations(account).unwrap().is_empty());
    assert!(store.save_draft(draft, &content("y"), 2).unwrap());

    // A failed or waiting operation of the draft can be retried at once.
    store.queue_send(draft, &content("y"), 5, None).unwrap();
    let op = store.operations(account).unwrap()[0].id;
    store.defer_operation(op, 9000, "Offline.").unwrap();
    store.retry_draft_operations(draft, 6).unwrap();
    assert_eq!(store.due_operations(6).unwrap().len(), 1);
    store.fail_operation(op, "Refused.").unwrap();
    store.retry_draft_operations(draft, 7).unwrap();
    assert_eq!(store.due_operations(7).unwrap().len(), 1);
}

pub fn discarding_queues_removal_only_when_copies_may_exist<S: Store>(store: &S) {
    let account = account(store);

    let never_saved = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    store.save_draft(never_saved, &content("x"), 1).unwrap();
    store.queue_discard(never_saved, 2).unwrap();
    assert!(store.draft(never_saved).unwrap().is_none());
    // The waiting save went with the draft and nothing is left to remove.
    assert!(store.operations(account).unwrap().is_empty());

    let saved = store
        .create_draft(&new_draft(account, "d2@example.test"))
        .unwrap();
    store
        .record_draft_saved(saved, &rid("e2"), &WriteCheckpoint("c2".into()))
        .unwrap();
    store.queue_discard(saved, 3).unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        OperationKind::DiscardDraft { message_id, remote_id: Some(r), unconfirmed_since: None }
            if message_id == "d2@example.test" && r == &rid("e2")
    ));
    store.finish_operation(ops[0].id).unwrap();

    // A save with an unknown outcome: the discard searches from the checkpoint.
    let unsure = store
        .create_draft(&new_draft(account, "d3@example.test"))
        .unwrap();
    store
        .set_draft_checkpoint(unsure, Some(&WriteCheckpoint("c3".into())), true)
        .unwrap();
    store.queue_discard(unsure, 4).unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        OperationKind::DiscardDraft { remote_id: None, unconfirmed_since: Some(c), .. }
            if c.0 == "c3"
    ));
    store.finish_operation(ops[0].id).unwrap();

    // An attempt in flight marks the draft as possibly written.
    let flying = store
        .create_draft(&new_draft(account, "d4@example.test"))
        .unwrap();
    store
        .set_draft_checkpoint(flying, Some(&WriteCheckpoint("c4".into())), false)
        .unwrap();
    store.save_draft(flying, &content("x"), 5).unwrap();
    let op = store.operations(account).unwrap()[0].id;
    store.begin_attempt(op).unwrap();
    store.queue_discard(flying, 6).unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        OperationKind::DiscardDraft {
            unconfirmed_since: Some(_),
            ..
        }
    ));

    // Discarding a draft that is gone does nothing.
    store.queue_discard(DraftId(9999), 7).unwrap();
    assert_eq!(store.operations(account).unwrap().len(), 1);

    // Removal of copies by message id, for a draft the queue lost track of.
    store
        .queue_discard_copies(account, "gone@example.test", Some(&rid("e9")), None, 8)
        .unwrap();
    assert_eq!(kinds(store, account), ["discard", "discard"]);
}

/// "Edit original" (card ux-91, D89): the quote goes, the content stays,
/// and a draft being sent is not touched.
pub fn a_drafts_quote_can_be_dropped<S: Store>(store: &S) {
    let account = account(store);
    let mut seed = new_draft(account, "q1@example.test");
    seed.quote = Some(Quote {
        html: "<p>q</p>".into(),
        text: "q".into(),
    });
    let draft = store.create_draft(&seed).unwrap();
    store.save_draft(draft, &content("body"), 1).unwrap();
    assert!(store.drop_draft_quote(draft).unwrap());
    let stored = store.draft(draft).unwrap().unwrap();
    assert_eq!(stored.quote, None);
    assert_eq!(stored.content.subject, "body");

    seed.message_id = "q2@example.test".into();
    let sending = store.create_draft(&seed).unwrap();
    store
        .queue_send(sending, &content("send"), 2, None)
        .unwrap();
    assert!(!store.drop_draft_quote(sending).unwrap());
    assert_eq!(store.draft(sending).unwrap().unwrap().quote, seed.quote);
    assert!(!store.drop_draft_quote(DraftId(999_999)).unwrap());
}

pub fn moving_a_draft_copies_it_and_discards_the_old_one<S: Store>(store: &S) {
    let from = account(store);
    let to = store
        .create_account(&NewAccount {
            name: "bob@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    let mut seed = new_draft(from, "m1@example.test");
    seed.quote = Some(Quote {
        html: "<p>q</p>".into(),
        text: "> q".into(),
    });
    seed.in_reply_to = vec!["orig@example.org".into()];
    let old = store.create_draft(&seed).unwrap();
    store.save_draft(old, &content("x"), 1).unwrap();
    store
        .add_draft_attachment(old, "a.txt", "text/plain", b"abc", 2)
        .unwrap();
    // The old draft has a copy on its server.
    store
        .record_draft_saved(old, &rid("e1"), &WriteCheckpoint("c1".into()))
        .unwrap();

    let mut moved = new_draft(to, "m2@example.test");
    moved.content = content("moved");
    moved.quote = seed.quote.clone();
    moved.in_reply_to = seed.in_reply_to.clone();
    moved.now = 3;
    let new = store.move_draft(old, &moved).unwrap().unwrap();
    assert_ne!(new, old);
    assert!(store.draft(old).unwrap().is_none());
    assert!(store.draft_attachments(old).unwrap().is_empty());
    let stored = store.draft(new).unwrap().unwrap();
    assert_eq!(stored.account, to);
    assert_eq!(stored.message_id, "m2@example.test");
    assert_eq!(stored.content.subject, "moved");
    assert_eq!(stored.quote, seed.quote);
    assert_eq!(stored.in_reply_to, ["orig@example.org"]);
    assert_eq!(stored.remote_id, None);
    let files = store.draft_attachments(new).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "a.txt");
    assert_eq!(
        store.draft_attachment_data(files[0].id).unwrap().as_deref(),
        Some(&b"abc"[..])
    );
    // The old account removes its copy; the new one saves the draft.
    let ops = store.operations(from).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        OperationKind::DiscardDraft { message_id, remote_id: Some(r), .. }
            if message_id == "m1@example.test" && r == &rid("e1")
    ));
    assert_eq!(kinds(store, to), ["save"]);
    assert!(
        matches!(store.operations(to).unwrap()[0].kind, OperationKind::SaveDraft(d) if d == new)
    );

    // A draft that was never saved leaves nothing to remove.
    let fresh = store
        .create_draft(&new_draft(from, "m3@example.test"))
        .unwrap();
    let mut back = new_draft(to, "m4@example.test");
    back.now = 4;
    store.move_draft(fresh, &back).unwrap().unwrap();
    assert_eq!(kinds(store, from), ["discard"]);

    // Gone or frozen drafts do not move, and nothing changes.
    assert_eq!(
        store
            .move_draft(DraftId(9999), &new_draft(to, "m5@example.test"))
            .unwrap(),
        None
    );
    store.queue_send(new, &content("moved"), 5, None).unwrap();
    assert_eq!(
        store
            .move_draft(new, &new_draft(from, "m6@example.test"))
            .unwrap(),
        None
    );
    assert_eq!(store.draft(new).unwrap().unwrap().account, to);
    assert_eq!(store.drafts(from).unwrap().len(), 0);
}

pub fn draft_attachments_follow_the_draft<S: Store>(store: &S) {
    let account = account(store);
    let draft = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    let a = store
        .add_draft_attachment(draft, "a.txt", "text/plain", b"hello", 1)
        .unwrap()
        .unwrap();
    let b = store
        .add_draft_attachment(draft, "b.bin", "application/octet-stream", b"xy", 2)
        .unwrap()
        .unwrap();
    // The additions share one waiting save.
    assert_eq!(kinds(store, account), ["save"]);
    let listed = store.draft_attachments(draft).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(
        (listed[0].id, listed[0].name.as_str(), listed[0].size),
        (a, "a.txt", 5)
    );
    assert_eq!(listed[1].content_type, "application/octet-stream");
    assert_eq!(
        store.draft_attachment_data(a).unwrap().as_deref(),
        Some(&b"hello"[..])
    );
    assert!(
        store
            .add_draft_attachment(DraftId(9999), "x", "text/plain", b"x", 3)
            .unwrap()
            .is_none()
    );

    // An attachment of another draft is not removed through this one.
    let other = store
        .create_draft(&new_draft(account, "d2@example.test"))
        .unwrap();
    assert!(store.remove_draft_attachment(other, a, 4).unwrap());
    assert_eq!(store.draft_attachments(draft).unwrap().len(), 2);
    assert!(store.remove_draft_attachment(draft, a, 5).unwrap());
    assert!(store.draft_attachment_data(a).unwrap().is_none());
    assert_eq!(store.draft_attachments(draft).unwrap().len(), 1);

    // Frozen drafts take no changes; deleting the draft deletes the files and
    // the operations that read it.
    store.queue_send(draft, &content("x"), 6, None).unwrap();
    assert!(!store.remove_draft_attachment(draft, b, 7).unwrap());
    store.delete_draft(draft).unwrap();
    assert!(store.draft(draft).unwrap().is_none());
    assert!(store.draft_attachments(draft).unwrap().is_empty());
    assert!(store.draft_attachment_data(b).unwrap().is_none());
    assert!(
        store
            .operations(account)
            .unwrap()
            .iter()
            .all(|o| o.kind.draft() != Some(draft))
    );
}

pub fn a_draft_is_matched_to_its_copy_by_message_id<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    let draft = store
        .create_draft(&new_draft(account, "e1@example.test"))
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["a"], Some(2), true),
            ],
        )
        .unwrap();
    store
        .upsert_emails(other, &[email("e1", &["a"], Some(1), true)])
        .unwrap();
    let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
    let e2 = store.emails_by_remote(account, &[rid("e2")]).unwrap()[0].id;
    let foreign = store.emails_by_remote(other, &[rid("e1")]).unwrap()[0].id;
    assert_eq!(store.draft_for_email(e1).unwrap(), Some(draft));
    assert_eq!(store.draft_for_email(e2).unwrap(), None);
    assert_eq!(store.draft_for_email(foreign).unwrap(), None);
}

pub fn deleting_an_account_deletes_its_drafts<S: Store>(store: &S) {
    let account = account(store);
    let kept = self::account(store);
    store
        .replace_identities(account, &[identity("i1", "a@example.test", "")])
        .unwrap();
    let draft = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    store
        .add_draft_attachment(draft, "a.txt", "text/plain", b"a", 1)
        .unwrap();
    let survivor = store
        .create_draft(&new_draft(kept, "d2@example.test"))
        .unwrap();
    store.delete_account(account).unwrap();
    assert!(store.draft(draft).unwrap().is_none());
    assert!(store.draft_attachments(draft).unwrap().is_empty());
    assert!(store.identities(account).unwrap().is_empty());
    assert!(store.draft(survivor).unwrap().is_some());
}

pub fn emails_by_remote_keep_the_order_given<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(1), true),
                email("e2", &["a"], Some(2), true),
            ],
        )
        .unwrap();
    let list = store
        .emails_by_remote(account, &[rid("e1"), rid("x"), rid("e2")])
        .unwrap();
    assert_eq!(subjects(&list), ["Subject e1", "Subject e2"]);
    assert!(
        store
            .emails_by_remote(other, &[rid("e1")])
            .unwrap()
            .is_empty()
    );
}

/// A backend that answers from a fixed account and a queue of change sets.
struct Scripted {
    caps: MailCapabilities,
    mailboxes: Vec<RemoteMailbox>,
    emails: Vec<EmailSummary>,
    changes: VecDeque<ChangesOutcome>,
}

impl MailBackend for Scripted {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(self.mailboxes.clone())
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Ok(EmailPage {
            emails: self
                .emails
                .iter()
                .filter(|e| e.mailboxes.contains(mailbox))
                .take(page.limit as usize)
                .cloned()
                .collect(),
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Ok(self
            .emails
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Ok(b"Subject: hi\r\n\r\nbody\r\n".to_vec())
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken("s1".into()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.changes
            .pop_front()
            .ok_or(MailError::Protocol("no scripted changes".into()))
    }
}

pub fn sync_stores_and_updates_mail<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Scripted {
        caps: MailCapabilities {
            mailboxes: true,
            email_in_several_mailboxes: true,
            sync_scope: SyncScopeKind::Account,
            change_tracking: ChangeTracking::Exact,
            custom_keywords: true,
            stable_mailbox_ids: true,
            server_preview: true,
            server_threads: true,
            server_search: true,
            list_by_date: true,
            list_ids: false,
        },
        mailboxes: vec![
            mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
            mailbox("h", "Projects", None),
        ],
        emails: vec![
            threaded(email("e1", &["a"], Some(100), true), "T1"),
            threaded(email("e2", &["a", "h"], Some(200), false), "T2"),
        ],
        changes: VecDeque::new(),
    };
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert!(report.full);
    let inbox = local(store, account, "a");
    assert_eq!(
        subjects(
            &store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
                .unwrap()
        ),
        ["Subject e2", "Subject e1"]
    );
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some("s1")
    );
    let inbox_row = store.mailbox(inbox).unwrap().unwrap();
    assert!(inbox_row.list_complete);
    assert_eq!(inbox_row.list_before, Some(100));

    backend
        .emails
        .push(threaded(email("e3", &["h"], Some(300), false), "T3"));
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: vec![rid("e3")],
        updated: Vec::new(),
        removed: Removed::Listed(vec![rid("e1")]),
        new_state: SyncToken("s2".into()),
    }));
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert_eq!((report.full, report.stored, report.removed), (false, 1, 1));
    assert_eq!(
        subjects(
            &store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
                .unwrap()
        ),
        ["Subject e2"]
    );
    let e3 = store.emails_by_remote(account, &[rid("e3")]).unwrap()[0].id;
    let raw = now(raw_message(&mut backend, store, e3, 0)).unwrap();
    assert_eq!(store.raw_body(e3).unwrap(), Some(raw));
}

/// The sync report counts rows the store removed, not ids the backend
/// listed as gone: an IMAP `VANISHED (EARLIER)` range is expanded to every
/// UID below the old `UIDNEXT`, most of which the store never held (D49).
pub fn removed_counts_only_rows_the_store_held<S: Store>(store: &S) {
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        let account = account(store);
        let mut backend = Scripted {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: scope == SyncScopeKind::Account,
                sync_scope: scope,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: false,
                list_by_date: false,
                list_ids: false,
            },
            mailboxes: vec![mailbox("a", "Inbox", Some(MailboxRole::Inbox))],
            emails: vec![
                threaded(email("e1", &["a"], Some(100), true), "T1"),
                threaded(email("e2", &["a"], Some(200), false), "T2"),
            ],
            changes: VecDeque::new(),
        };
        now(sync_account(&mut backend, store, account)).unwrap();
        let mut gone = vec![rid("e1")];
        gone.extend((3..3600).map(|n| rid(&format!("u{n}"))));
        backend.emails.retain(|e| e.id != rid("e1"));
        backend.changes.push_back(ChangesOutcome::Changes(Changes {
            created: Vec::new(),
            updated: Vec::new(),
            removed: Removed::Listed(gone),
            new_state: SyncToken("s2".into()),
        }));
        let report = now(sync_account(&mut backend, store, account)).unwrap();
        assert_eq!(report.removed, 1, "{scope:?}");
        assert_eq!(report.unknown_removed, 3597, "{scope:?}");
        assert!(
            store
                .emails_by_remote(account, &[rid("e1")])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.emails_by_remote(account, &[rid("e2")]).unwrap().len(),
            1
        );
    }
}

/// The folder counts follow the user's own changes at once, and a sync that
/// reads the server's counts before the queue has sent those changes keeps
/// them (card ux-76): the server's count is taken, then the pending changes
/// are applied on top of the server's state of their emails. Once the
/// changes are on the server, the counts are the server's.
pub fn unread_counts_keep_pending_changes_through_a_sync<S: Store>(store: &S) {
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        let account = account(store);
        let counted = |id: &str, name: &str, role, total, unread| RemoteMailbox {
            total_emails: Some(total),
            unread_emails: Some(unread),
            ..mailbox(id, name, role)
        };
        let unchanged = |n: usize| {
            (0..n)
                .map(|_| {
                    ChangesOutcome::Changes(Changes {
                        created: Vec::new(),
                        updated: Vec::new(),
                        removed: Removed::Listed(Vec::new()),
                        new_state: SyncToken("s2".into()),
                    })
                })
                .collect::<VecDeque<_>>()
        };
        let mut backend = Scripted {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: scope == SyncScopeKind::Account,
                sync_scope: scope,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: false,
                list_by_date: false,
                list_ids: false,
            },
            mailboxes: vec![
                counted("a", "Inbox", Some(MailboxRole::Inbox), 3, 2),
                counted("h", "Projects", None, 0, 0),
                counted("t", "Deleted Items", Some(MailboxRole::Trash), 1, 1),
            ],
            emails: vec![
                threaded(email("e1", &["a"], Some(100), true), "T1"),
                threaded(email("e2", &["a"], Some(200), false), "T2"),
                threaded(email("e3", &["a"], Some(300), false), "T3"),
                threaded(email("e4", &["t"], Some(50), false), "T4"),
            ],
            changes: VecDeque::new(),
        };
        now(sync_account(&mut backend, store, account)).unwrap();
        let inbox = local(store, account, "a");
        let projects = local(store, account, "h");
        let counts = |id: MailboxId| {
            let m = store.mailbox(id).unwrap().unwrap();
            (m.total, m.unread)
        };
        assert_eq!(counts(inbox), (Some(3), Some(2)), "{scope:?}");

        // Read one message and move another; both wait in the queue.
        let e2 = store.emails_by_remote(account, &[rid("e2")]).unwrap()[0].id;
        let e3 = store.emails_by_remote(account, &[rid("e3")]).unwrap()[0].id;
        queue::set_keyword(store, &TestClock, e2, Keyword::SEEN, true).unwrap();
        queue::move_email(store, &TestClock, e3, Some(inbox), projects).unwrap();
        assert_eq!(counts(inbox), (Some(2), Some(0)), "{scope:?}");
        assert_eq!(counts(projects), (Some(1), Some(1)), "{scope:?}");

        // A sync before the queue ran: the server has neither change, and
        // neither email is among its changes.
        backend.changes = unchanged(3);
        now(sync_account(&mut backend, store, account)).unwrap();
        assert_eq!(counts(inbox), (Some(2), Some(0)), "{scope:?}");
        assert_eq!(counts(projects), (Some(1), Some(1)), "{scope:?}");

        // Unread again: the count goes back up at once and through a sync.
        queue::set_keyword(store, &TestClock, e2, Keyword::SEEN, false).unwrap();
        assert_eq!(counts(inbox), (Some(2), Some(1)), "{scope:?}");
        backend.changes = unchanged(3);
        now(sync_account(&mut backend, store, account)).unwrap();
        assert_eq!(counts(inbox), (Some(2), Some(1)), "{scope:?}");

        // Deleted for good: the row is gone, the server still counts it.
        let trash = local(store, account, "t");
        let e4 = store.emails_by_remote(account, &[rid("e4")]).unwrap()[0].id;
        queue::destroy_email(store, &TestClock, e4).unwrap();
        assert_eq!(counts(trash), (Some(0), Some(0)), "{scope:?}");
        backend.changes = unchanged(3);
        now(sync_account(&mut backend, store, account)).unwrap();
        assert_eq!(counts(trash), (Some(0), Some(0)), "{scope:?}");
        assert!(
            store
                .emails_by_remote(account, &[rid("e4")])
                .unwrap()
                .is_empty()
        );

        // The queue sent everything: the server's counts are taken as they are.
        for op in store.operations(account).unwrap() {
            store.finish_operation(op.id).unwrap();
        }
        backend.mailboxes = vec![
            counted("a", "Inbox", Some(MailboxRole::Inbox), 2, 1),
            counted("h", "Projects", None, 1, 1),
            counted("t", "Deleted Items", Some(MailboxRole::Trash), 0, 0),
        ];
        backend.changes = unchanged(3);
        now(sync_account(&mut backend, store, account)).unwrap();
        assert_eq!(counts(inbox), (Some(2), Some(1)), "{scope:?}");
        assert_eq!(counts(projects), (Some(1), Some(1)), "{scope:?}");
        assert_eq!(counts(trash), (Some(0), Some(0)), "{scope:?}");
    }
}

/// A backend that lists ids in pages of `page`, newest first, with the
/// position as its cursor, and records what the engine asked for (D49).
struct Paged {
    inner: Scripted,
    page: usize,
    /// Every `list_ids` call: the mailbox and the cursor.
    listed: Vec<(String, Option<String>)>,
    /// Every `get_emails` call.
    got: Vec<Vec<RemoteEmailId>>,
    /// Ids listed but gone by the time they are asked for.
    vanish: Vec<RemoteEmailId>,
    /// Ids `list_ids` leaves out, as a listing that skipped them would.
    hidden: Vec<RemoteEmailId>,
    /// Lists with JMAP's cursor, `<second>:<skip>` (card ux-33), instead of
    /// a position.
    seconds: bool,
    /// Before the n-th `list_ids` call (from 1) is answered, this email is
    /// removed from the server.
    remove_before: Vec<(usize, RemoteEmailId)>,
    /// The state `count_ids` reports its count at.
    state: String,
    /// Lists pages at once with their summaries (card perf-08).
    at_once: bool,
    /// Pages asked of `list_pages`: the mailbox and the pages asked.
    asked: Vec<(String, u32)>,
    /// `list_pages` fails the page of this mailbox that is the n-th it
    /// lists (from 0) over all its calls.
    fail_page: Option<(String, usize)>,
    /// Pages `list_pages` listed so far.
    pages_listed: usize,
}

impl Paged {
    fn new(emails: Vec<EmailSummary>, page: usize) -> Self {
        Self {
            inner: Scripted {
                caps: MailCapabilities {
                    mailboxes: true,
                    email_in_several_mailboxes: true,
                    sync_scope: SyncScopeKind::Account,
                    change_tracking: ChangeTracking::Exact,
                    custom_keywords: true,
                    stable_mailbox_ids: true,
                    server_preview: true,
                    server_threads: false,
                    server_search: false,
                    list_by_date: false,
                    list_ids: true,
                },
                mailboxes: vec![
                    mailbox("t", "Deleted Items", Some(MailboxRole::Trash)),
                    mailbox("p", "Projects", None),
                    mailbox("s", "Sent", Some(MailboxRole::Sent)),
                    mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                ],
                emails,
                changes: VecDeque::new(),
            },
            page,
            listed: Vec::new(),
            got: Vec::new(),
            vanish: Vec::new(),
            hidden: Vec::new(),
            seconds: false,
            remove_before: Vec::new(),
            state: "s1".into(),
            at_once: false,
            asked: Vec::new(),
            fail_page: None,
            pages_listed: 0,
        }
    }

    /// The page after the cursor `<second>:<skip>`, as the JMAP backend
    /// lists: messages received at or before the second, newest first,
    /// ties in id order, skipping the ones of that second already listed.
    fn list_seconds(&self, mailbox: &RemoteMailboxId, cursor: Option<&PageCursor>) -> IdPage {
        let (second, skip) = cursor.map_or((i64::MAX, 0), |c| {
            let (t, n) = c.0.split_once(':').unwrap();
            (t.parse().unwrap(), n.parse::<usize>().unwrap())
        });
        let mut all: Vec<&EmailSummary> = self
            .inner
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox) && e.received_at.unwrap() <= second)
            .collect();
        all.sort_by(|a, b| b.received_at.cmp(&a.received_at).then(a.id.0.cmp(&b.id.0)));
        let page: Vec<&EmailSummary> = all.iter().skip(skip).take(self.page).copied().collect();
        let next = (skip + page.len() < all.len()).then(|| {
            let oldest = page.last().unwrap().received_at.unwrap();
            let in_second = page
                .iter()
                .filter(|e| e.received_at == Some(oldest))
                .count();
            let skip = if oldest == second {
                skip + in_second
            } else {
                in_second
            };
            PageCursor(format!("{oldest}:{skip}"))
        });
        IdPage {
            ids: page.iter().map(|e| e.id.clone()).collect(),
            next,
            total: u32::try_from(all.len()).ok(),
        }
    }
}

impl MailBackend for Paged {
    fn capabilities(&self) -> &MailCapabilities {
        &self.inner.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        self.inner.list_mailboxes().await
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        self.inner.list_emails(mailbox, page).await
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        self.got.push(ids.to_vec());
        let ids: Vec<RemoteEmailId> = ids
            .iter()
            .filter(|id| !self.vanish.contains(id))
            .cloned()
            .collect();
        self.inner.get_emails(&ids).await
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        self.inner.fetch_raw(id).await
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        self.inner.current_state(scope).await
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.inner.changes(scope, since).await
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        _limit: u32,
    ) -> Result<IdPage, MailError> {
        self.listed
            .push((mailbox.0.clone(), cursor.map(|c| c.0.clone())));
        let calls = self.listed.len();
        let removed: Vec<RemoteEmailId> = self
            .remove_before
            .iter()
            .filter(|(n, _)| *n == calls)
            .map(|(_, id)| id.clone())
            .collect();
        self.inner.emails.retain(|e| !removed.contains(&e.id));
        let mut page = self.list_page(mailbox, cursor)?;
        page.ids.retain(|id| !self.hidden.contains(id));
        Ok(page)
    }

    fn lists_pages_at_once(&self) -> bool {
        self.at_once
    }

    async fn list_pages(&mut self, asks: &[PageAsk], limit: u32) -> ListedPages {
        let mut mailboxes = Vec::new();
        let mut requests = 0;
        for ask in asks {
            self.asked.push((ask.mailbox.0.clone(), ask.pages));
            let mut cursor = ask.cursor.clone();
            let mut pages = Vec::new();
            let mut failed = None;
            for _ in 0..ask.pages {
                if self.fail_page.as_ref() == Some(&(ask.mailbox.0.clone(), self.pages_listed)) {
                    failed = Some(MailError::Protocol("a page failed".into()));
                    break;
                }
                let page = self
                    .list_ids(&ask.mailbox, cursor.as_ref(), limit)
                    .await
                    .unwrap();
                cursor.clone_from(&page.next);
                let end = page.next.is_none();
                let summaries = self.at_once.then(|| {
                    self.inner
                        .emails
                        .iter()
                        .filter(|e| page.ids.contains(&e.id))
                        .cloned()
                        .collect()
                });
                requests += 1;
                self.pages_listed += 1;
                pages.push(ListedPage { page, summaries });
                if end {
                    break;
                }
            }
            mailboxes.push(match failed {
                Some(e) if pages.is_empty() => Err(e),
                _ => Ok(pages),
            });
        }
        ListedPages {
            requests,
            mailboxes,
        }
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        let count = self
            .inner
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .count();
        Ok(IdCount {
            count: u32::try_from(count).unwrap(),
            state: Some(SyncToken(self.state.clone())),
        })
    }
}

impl Paged {
    fn list_page(
        &self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
    ) -> Result<IdPage, MailError> {
        if self.seconds {
            return Ok(self.list_seconds(mailbox, cursor));
        }
        let start: usize = match cursor {
            None => 0,
            Some(c) => {
                c.0.strip_prefix("at:")
                    .and_then(|n| n.parse().ok())
                    .ok_or_else(|| MailError::InvalidReference("cursor".into()))?
            }
        };
        let mut all: Vec<&EmailSummary> = self
            .inner
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.received_at));
        let end = (start + self.page).min(all.len());
        Ok(IdPage {
            ids: all[start.min(end)..end]
                .iter()
                .map(|e| e.id.clone())
                .collect(),
            next: (end < all.len()).then(|| PageCursor(format!("at:{end}"))),
            total: u32::try_from(all.len() - start.min(end)).ok(),
        })
    }
}

/// An account whose first sync stored nothing yet: the mailboxes and a
/// sync state, as after the newest-100 listing of a large account.
fn backfill_account<S: Store>(store: &S, backend: &Paged) -> AccountId {
    let account = account(store);
    store
        .replace_mailboxes(account, &backend.inner.mailboxes)
        .unwrap();
    store.set_mail_state(account, Some("s1")).unwrap();
    account
}

fn mailbox_ids<S: Store>(store: &S, account: AccountId, remote: &[&str]) -> Vec<MailboxId> {
    remote.iter().map(|r| local(store, account, r)).collect()
}

/// The header backfill (D49): the open folder first, then the Inbox, Sent,
/// the user's folders and Deleted Items, a page at a time; only missing
/// summaries are fetched; a new run (an app restart) continues from the
/// stored cursor; nothing is queued for backfilled mail.
pub fn backfill_fills_every_folder_in_order_and_resumes<S: Store>(store: &S) {
    let mut emails: Vec<EmailSummary> = (0..5)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), i % 2 == 0))
        .collect();
    emails.push(email("both", &["a", "p"], Some(50), true));
    emails.push(email("sent1", &["s"], Some(60), true));
    emails.push(email("proj1", &["p"], Some(70), false));
    emails.push(email("bin1", &["t"], Some(80), true));
    let mut backend = Paged::new(emails, 2);
    let account = backfill_account(store, &backend);
    // The newest Inbox message is stored already, as by the first sync.
    store
        .upsert_emails(account, &[backend.inner.emails[4].clone()])
        .unwrap();
    let [inbox, sent, projects, trash] = mailbox_ids(store, account, &["a", "s", "p", "t"])[..]
    else {
        unreachable!()
    };
    let all = store.mailboxes(account).unwrap();
    assert_eq!(backfill_order(&all, None), [inbox, sent, projects, trash]);
    assert_eq!(
        backfill_order(&all, Some(projects)),
        [projects, inbox, sent, trash]
    );

    // The open folder goes first: Projects, in one page of two.
    let step = now(backfill_step(&mut backend, store, account, Some(projects))).unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox: projects,
            stored: 2,
            done: true
        }
    );
    // The Inbox: in4 is stored, so only in3 is fetched.
    let step = now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox: inbox,
            stored: 1,
            done: false
        }
    );
    assert_eq!(backend.got.last().unwrap(), &[rid("in3")]);
    let place = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(place.backfill_cursor.as_deref(), Some("at:2"));

    // The app restarts: a new connection continues from the stored place.
    let emails = backend.inner.emails.clone();
    let mut backend = Paged::new(emails, 2);
    let mut steps = Vec::new();
    loop {
        match now(backfill_step(&mut backend, store, account, None)).unwrap() {
            BackfillStep::More { mailbox, done, .. } => steps.push((mailbox, done)),
            BackfillStep::Done => break,
            BackfillStep::Waiting => panic!("the account has synced"),
        }
        assert!(steps.len() < 20, "the backfill does not end");
    }
    assert_eq!(
        steps,
        [(inbox, false), (inbox, true), (sent, true), (trash, true)]
    );
    assert_eq!(backend.listed[0], ("a".into(), Some("at:2".into())));
    // "both" is in the Inbox and Projects: listed by both, fetched once.
    let fetched: Vec<&RemoteEmailId> = backend.got.iter().flatten().collect();
    assert!(!fetched.contains(&&rid("both")));
    let mut counts = store.mailbox_stored_counts(account).unwrap();
    counts.sort();
    let mut expected = vec![(inbox, 6), (sent, 1), (projects, 2), (trash, 1)];
    expected.sort();
    assert_eq!(counts, expected);
    for m in store.mailboxes(account).unwrap() {
        assert!(m.backfill_done, "{}", m.name);
    }
    // Old mail: nothing was queued for it.
    assert!(store.operations(account).unwrap().is_empty());
    assert_eq!(
        now(backfill_step(&mut backend, store, account, Some(inbox))).unwrap(),
        BackfillStep::Done
    );
}

/// The header backfill several pages at a time (card perf-08): each round
/// gives the pages to the folders in the order of D49, the summaries the
/// store lacks are stored (fetched once although listed by two folders),
/// each folder keeps its own place, and with `first_only` only the first
/// folder is listed.
pub fn backfill_in_rounds_fills_several_folders_at_once<S: Store>(store: &S) {
    let mut emails: Vec<EmailSummary> = (0..5)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), i % 2 == 0))
        .collect();
    emails.push(email("both", &["a", "p"], Some(50), true));
    emails.push(email("sent1", &["s"], Some(60), true));
    emails.push(email("proj1", &["p"], Some(70), false));
    emails.push(email("bin1", &["t"], Some(80), true));
    let mut backend = Paged::new(emails, 2);
    let account = backfill_account(store, &backend);
    store
        .upsert_emails(account, &[backend.inner.emails[4].clone()])
        .unwrap();
    let [inbox, sent, projects, trash] = mailbox_ids(store, account, &["a", "s", "p", "t"])[..]
    else {
        unreachable!()
    };

    // Only the first folder: two rounds of one page of the Inbox (each
    // folder seems to need one page by its total).
    let step = now(backfill_pages(
        &mut backend,
        store,
        account,
        None,
        3,
        2,
        true,
    ))
    .unwrap();
    assert_eq!(
        step,
        PagesStep::More {
            mailboxes: vec![(inbox, false)],
            stored: 3,
            // Two listings and two gets of the missing summaries.
            requests: 4,
        }
    );
    assert_eq!(
        store
            .mailbox(inbox)
            .unwrap()
            .unwrap()
            .backfill_cursor
            .as_deref(),
        Some("at:4")
    );

    // Every folder: the Inbox's last page, Sent, Projects and Deleted
    // Items in the first round; nothing is left for a second.
    let step = now(backfill_pages(
        &mut backend,
        store,
        account,
        None,
        4,
        2,
        false,
    ))
    .unwrap();
    let PagesStep::More {
        mailboxes, stored, ..
    } = step
    else {
        panic!("{step:?}")
    };
    assert_eq!(
        mailboxes,
        [(inbox, true), (sent, true), (projects, true), (trash, true)]
    );
    // in0, sent1, proj1, both and bin1; "both" is listed twice, fetched once.
    assert_eq!(stored, 5);
    let fetched: Vec<&RemoteEmailId> = backend.got.iter().flatten().collect();
    assert_eq!(fetched.iter().filter(|id| ***id == rid("both")).count(), 1);
    let mut counts = store.mailbox_stored_counts(account).unwrap();
    counts.sort();
    let mut expected = vec![(inbox, 6), (sent, 1), (projects, 2), (trash, 1)];
    expected.sort();
    assert_eq!(counts, expected);
    for m in store.mailboxes(account).unwrap() {
        assert!(m.backfill_done, "{}", m.name);
    }
    assert!(store.operations(account).unwrap().is_empty());
    assert_eq!(
        now(backfill_pages(
            &mut backend,
            store,
            account,
            None,
            4,
            2,
            false
        ))
        .unwrap(),
        PagesStep::Done
    );
}

/// A message removed between the listing and the get is not stored; a
/// cursor the backend cannot continue starts the mailbox again; a backend
/// without `list_ids` and an account before its first sync are told apart.
pub fn backfill_skips_what_is_gone_and_restarts_a_stale_cursor<S: Store>(store: &S) {
    let emails: Vec<EmailSummary> = (0..3)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), true))
        .collect();
    let mut backend = Paged::new(emails, 2);
    let account = account(store);
    store
        .replace_mailboxes(account, &backend.inner.mailboxes)
        .unwrap();
    assert_eq!(
        now(backfill_step(&mut backend, store, account, None)).unwrap(),
        BackfillStep::Waiting
    );
    store.set_mail_state(account, Some("s1")).unwrap();
    let inbox = local(store, account, "a");
    backend.vanish.push(rid("in2"));
    let step = now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox: inbox,
            stored: 1,
            done: false
        }
    );
    assert!(
        store
            .emails_by_remote(account, &[rid("in2")])
            .unwrap()
            .is_empty()
    );

    store
        .set_mailbox_backfill(inbox, Some("from another version"), false)
        .unwrap();
    let step = now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox: inbox,
            stored: 0,
            done: false
        }
    );
    let place = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!((place.backfill_cursor, place.backfill_done), (None, false));
    // From the newest again: in1 is stored and skipped, in0 fetched later.
    let step = now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox: inbox,
            stored: 0,
            done: false
        }
    );

    backend.inner.caps.list_ids = false;
    assert!(matches!(
        now(backfill_step(&mut backend, store, account, None)),
        Err(nomailer_core::sync::SyncError::Unsupported(_))
    ));
}

/// A reset of the account's state (JMAP `cannotCalculateChanges`) during
/// the backfill drops the stored mail and the backfill's place; the first
/// listing marks the folders that fit in it complete, and the backfill
/// starts again at the newest for the others.
pub fn backfill_starts_again_after_a_reset<S: Store>(store: &S) {
    let emails: Vec<EmailSummary> = (0..4)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), true))
        .collect();
    let mut backend = Paged::new(emails, 2);
    let account = backfill_account(store, &backend);
    let inbox = local(store, account, "a");
    now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert!(
        store
            .mailbox(inbox)
            .unwrap()
            .unwrap()
            .backfill_cursor
            .is_some()
    );
    backend.inner.changes.push_back(ChangesOutcome::Reset {
        new_state: SyncToken("s9".into()),
    });
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert!(report.full);
    // The scripted first listing returns the whole mailbox at once.
    for m in store.mailboxes(account).unwrap() {
        assert_eq!(
            (m.backfill_cursor.as_deref(), m.backfill_done),
            (None, true),
            "{}",
            m.name
        );
    }
    assert_eq!(
        now(backfill_step(&mut backend, store, account, None)).unwrap(),
        BackfillStep::Done
    );
}

/// The local effects of queued changes are applied again after every
/// backfill page (D49, step 5): a folder the user marked read, with the
/// change still queued, shows its backfilled mail read.
pub fn backfilled_pages_keep_queued_changes<S: Store>(store: &S) {
    let emails: Vec<EmailSummary> = (0..4)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), false))
        .collect();
    let mut backend = Paged::new(emails, 2);
    let account = backfill_account(store, &backend);
    let read = MailboxChange::MarkRead {
        mailbox: RemoteMailboxId("a".into()),
        before: 1000,
    };
    store.queue_mailbox_change(account, &read, 1).unwrap();
    let unread = |id: &str| {
        let local = store.emails_by_remote(account, &[rid(id)]).unwrap();
        local[0].is_unread()
    };
    now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert!(!unread("in3") && !unread("in2"));
    now(backfill_step(&mut backend, store, account, None)).unwrap();
    assert!(!unread("in1") && !unread("in0"));
}

fn set_totals<S: Store>(
    store: &S,
    account: AccountId,
    backend: &mut Paged,
    totals: &[(&str, u32)],
) {
    for m in &mut backend.inner.mailboxes {
        m.total_emails = Some(
            totals
                .iter()
                .find(|(id, _)| *id == m.id.0)
                .map_or(0, |(_, n)| *n),
        );
    }
    store
        .replace_mailboxes(account, &backend.inner.mailboxes)
        .unwrap();
}

fn stored_in<S: Store>(store: &S, mailbox: MailboxId) -> BTreeSet<String> {
    store
        .remote_ids_in_mailbox(mailbox)
        .unwrap()
        .into_iter()
        .map(|id| id.0)
        .collect()
}

fn repair_to_end<S: Store>(store: &S, backend: &mut Paged, mailbox: MailboxId) -> RepairReport {
    let mut repair = Repair::start(store, mailbox).unwrap();
    for _ in 0..20 {
        if let RepairStep::Done(report) =
            now(reconcile::repair_step(backend, store, &mut repair)).unwrap()
        {
            return report;
        }
    }
    panic!("the repair does not end");
}

/// JMAP lists ids with the cursor `<second>:<skip>`. When a message of the
/// cursor's second that was already listed is removed before the next
/// page, the skip passes over one that was not: the backfill ends with
/// that message missing (QA of card ux-33). The check after the next sync
/// finds the counts differ, and the repair fetches it (D49).
pub fn reconciliation_finds_an_id_the_second_cursor_skipped<S: Store>(store: &S) {
    let emails = vec![
        email("e3", &["a"], Some(100), true),
        email("e4", &["a"], Some(100), true),
        email("e5", &["a"], Some(100), true),
        email("e2", &["a"], Some(90), true),
        email("e1", &["a"], Some(80), true),
    ];
    let mut backend = Paged::new(emails, 2);
    backend.seconds = true;
    let account = backfill_account(store, &backend);
    let inbox = local(store, account, "a");
    // e3 and e4 are listed and stored first; then e3 is deleted on the
    // server before the second page.
    backend.remove_before.push((2, rid("e3")));
    for _ in 0..10 {
        if now(backfill_step(&mut backend, store, account, Some(inbox))).unwrap()
            == BackfillStep::Done
        {
            break;
        }
    }
    assert!(store.mailbox(inbox).unwrap().unwrap().backfill_done);
    // The skip happened: e5 was never listed.
    assert_eq!(
        stored_in(store, inbox),
        ["e1", "e2", "e3", "e4"].map(String::from).into()
    );

    // The next sync removes e3 and reads the folder's total from the server.
    set_totals(store, account, &mut backend, &[("a", 4)]);
    backend
        .inner
        .changes
        .push_back(ChangesOutcome::Changes(Changes {
            created: Vec::new(),
            updated: Vec::new(),
            removed: Removed::Listed(vec![rid("e3")]),
            new_state: SyncToken("s2".into()),
        }));
    backend.state = "s2".into();
    now(sync_account(&mut backend, store, account)).unwrap();

    let mut memo = CheckMemo::default();
    let check = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!(check.differ, [inbox]);
    let report = repair_to_end(store, &mut backend, inbox);
    assert_eq!(
        report,
        RepairReport {
            fetched: 1,
            removed: 0,
            kept: 0
        }
    );
    assert_eq!(
        stored_in(store, inbox),
        ["e1", "e2", "e4", "e5"].map(String::from).into()
    );
    assert!(
        reconcile::suspects(store, account, &mut memo)
            .unwrap()
            .is_empty()
    );
}

/// The repair of a complete folder (D49): a stored message the server no
/// longer has is removed; one the server moved to another folder leaves
/// this one; one the listing skipped but the server still has is kept. A
/// count taken at another state than the store's proves nothing; counts
/// that differ for a known reason (IMAP `\Deleted` messages) are counted
/// once; nothing is checked while a change is queued.
pub fn repair_removes_what_the_server_lost_and_keeps_what_a_listing_skipped<S: Store>(store: &S) {
    let mut emails: Vec<EmailSummary> = (0..4)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), true))
        .collect();
    emails.push(email("moved", &["p"], Some(50), true));
    let mut backend = Paged::new(emails, 3);
    let account = backfill_account(store, &backend);
    set_totals(store, account, &mut backend, &[("a", 4), ("p", 1)]);
    let inbox = local(store, account, "a");
    for _ in 0..20 {
        if now(backfill_step(&mut backend, store, account, None)).unwrap() == BackfillStep::Done {
            break;
        }
    }
    let mut memo = CheckMemo::default();
    let clean = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!((clean.counted, clean.differ.len()), (0, 0));

    // Faults the changes missed: a message the server lost, and one it
    // moved to Projects that the store still has in the Inbox.
    store
        .upsert_emails(
            account,
            &[
                email("ghost", &["a"], Some(10), true),
                email("moved", &["a"], Some(50), true),
            ],
        )
        .unwrap();
    backend.state = "s9".into();
    // Both folders' counts are off (Projects lacks "moved"); counts taken
    // at another state than the store's prove nothing.
    let racing = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!(
        (racing.counted, racing.inconclusive, racing.differ.len()),
        (2, 2, 0)
    );
    backend.state = "s1".into();
    let check = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!(check.differ.len(), 2);
    assert!(check.differ.contains(&inbox));

    backend.hidden.push(rid("in1"));
    let report = repair_to_end(store, &mut backend, inbox);
    assert_eq!(
        report,
        RepairReport {
            fetched: 0,
            removed: 2,
            kept: 1
        }
    );
    assert_eq!(
        stored_in(store, inbox),
        ["in0", "in1", "in2", "in3"].map(String::from).into()
    );
    assert_eq!(
        stored_in(store, local(store, account, "p")),
        ["moved"].map(String::from).into()
    );
    // Repairing the Inbox put Projects right too.
    assert!(
        reconcile::suspects(store, account, &mut memo)
            .unwrap()
            .is_empty()
    );
    backend.hidden.clear();

    // STATUS counts one message marked \Deleted that the listing leaves
    // out: counted once, then remembered as consistent.
    set_totals(store, account, &mut backend, &[("a", 5), ("p", 1)]);
    let first = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!((first.counted, first.differ.len()), (1, 0));
    let again = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!(again.counted, 0);

    // A queued change makes the counts differ on purpose.
    set_totals(store, account, &mut backend, &[("a", 7), ("p", 1)]);
    let read = MailboxChange::MarkRead {
        mailbox: RemoteMailboxId("a".into()),
        before: 1000,
    };
    store.queue_mailbox_change(account, &read, 1).unwrap();
    assert!(
        reconcile::suspects(store, account, &mut memo)
            .unwrap()
            .is_empty()
    );
}

/// A repair that cannot make the counts agree, here because the server
/// counts a message it neither lists nor returns by id, is remembered in
/// the store with the counts it ended at (card ux-39, D49): later checks
/// leave the folder alone, even with a fresh memo (an app restart), until
/// the stored count or the server's total changes.
pub fn a_repair_that_does_not_converge_waits_for_new_counts<S: Store>(store: &S) {
    let mut emails: Vec<EmailSummary> = (0..3)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), true))
        .collect();
    emails.push(email("phantom", &["a"], Some(50), true));
    let mut backend = Paged::new(emails, 2);
    backend.hidden.push(rid("phantom"));
    backend.vanish.push(rid("phantom"));
    let account = backfill_account(store, &backend);
    set_totals(store, account, &mut backend, &[("a", 4)]);
    let inbox = local(store, account, "a");
    for _ in 0..20 {
        if now(backfill_step(&mut backend, store, account, None)).unwrap() == BackfillStep::Done {
            break;
        }
    }
    assert_eq!(stored_in(store, inbox).len(), 3);
    assert!(store.repaired_counts(account).unwrap().is_empty());

    let mut memo = CheckMemo::default();
    let check = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
    assert_eq!(check.differ, [inbox]);
    let report = repair_to_end(store, &mut backend, inbox);
    assert_eq!(report, RepairReport::default());
    assert_eq!(
        store.repaired_counts(account).unwrap(),
        [(inbox, 3, Some(4))]
    );

    // The next syncs find the same counts: no count, no repair.
    for mut memo in [memo, CheckMemo::default()] {
        assert!(
            reconcile::suspects(store, account, &mut memo)
                .unwrap()
                .is_empty()
        );
        let again = now(reconcile::check(&mut backend, store, account, &mut memo)).unwrap();
        assert_eq!((again.counted, again.differ.len()), (0, 0));
    }

    // A new total from the server: checked again.
    set_totals(store, account, &mut backend, &[("a", 5)]);
    let mut memo = CheckMemo::default();
    assert_eq!(
        reconcile::suspects(store, account, &mut memo).unwrap(),
        [(inbox, 3)]
    );
    // Counts that agree again through a sync forget the pair, so a later
    // fault that lands on the same pair is checked.
    set_totals(store, account, &mut backend, &[("a", 3)]);
    assert!(
        reconcile::suspects(store, account, &mut memo)
            .unwrap()
            .is_empty()
    );
    assert!(store.repaired_counts(account).unwrap().is_empty());
    store
        .set_repaired_counts(inbox, Some((3, Some(4))))
        .unwrap();
    set_totals(store, account, &mut backend, &[("a", 5)]);
    let mut memo = CheckMemo::default();
    assert_eq!(
        reconcile::suspects(store, account, &mut memo).unwrap(),
        [(inbox, 3)]
    );
    // So is a new stored count.
    set_totals(store, account, &mut backend, &[("a", 4)]);
    store.remove_emails(account, &[rid("in0")]).unwrap();
    assert_eq!(
        reconcile::suspects(store, account, &mut memo).unwrap(),
        [(inbox, 2)]
    );

    // A repair that makes the counts agree forgets them.
    store
        .set_repaired_counts(inbox, Some((2, Some(4))))
        .unwrap();
    backend.hidden.clear();
    backend.vanish.clear();
    let report = repair_to_end(store, &mut backend, inbox);
    assert_eq!(report.fetched, 2);
    assert!(store.repaired_counts(account).unwrap().is_empty());

    // Starting the account's mail again forgets them too.
    store.set_repaired_counts(inbox, Some((5, None))).unwrap();
    store.clear_emails(account).unwrap();
    assert!(store.repaired_counts(account).unwrap().is_empty());
}

/// 2026-11-28T00:00:00Z, the time the prefetch tests run at.
const NOW: i64 = 1_795_824_000;
const DAY: i64 = 86_400;

/// A backend for the body prefetch (card ux-35): lists ids as [`Paged`]
/// does and returns bodies as large as each email's size, recording every
/// `fetch_raws` call.
struct Fetching {
    paged: Paged,
    batches: Vec<Vec<RemoteEmailId>>,
    /// Ids the server no longer has bodies for.
    gone: Vec<RemoteEmailId>,
    /// A batch with one of these fails with a server error.
    failing: Vec<RemoteEmailId>,
    downloads: bool,
}

impl Fetching {
    fn new(emails: Vec<EmailSummary>) -> Self {
        Self {
            paged: Paged::new(emails, 10),
            batches: Vec::new(),
            gone: Vec::new(),
            failing: Vec::new(),
            downloads: false,
        }
    }

    fn body(&self, id: &RemoteEmailId) -> Option<Vec<u8>> {
        if self.gone.contains(id) {
            return None;
        }
        let e = self.paged.inner.emails.iter().find(|e| &e.id == id)?;
        let mut raw = format!("Subject: {}\r\n\r\n", id.0).into_bytes();
        raw.resize(usize::try_from(e.size).unwrap(), b'x');
        Some(raw)
    }
}

impl MailBackend for Fetching {
    fn capabilities(&self) -> &MailCapabilities {
        self.paged.capabilities()
    }

    fn downloads_mail(&self) -> bool {
        self.downloads
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        self.paged.list_mailboxes().await
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        self.paged.list_emails(mailbox, page).await
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        self.paged.get_emails(ids).await
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        self.body(id).ok_or(MailError::NotFound)
    }

    async fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        _max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        self.batches.push(ids.to_vec());
        if ids.iter().any(|id| self.failing.contains(id)) {
            return Err(MailError::Network("HTTP 500".into()));
        }
        Ok(ids
            .iter()
            .filter_map(|id| Some((id.clone(), self.body(id)?)))
            .collect())
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        self.paged.current_state(scope).await
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.paged.changes(scope, since).await
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        self.paged.list_ids(mailbox, cursor, limit).await
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        self.paged.count_ids(mailbox).await
    }
}

/// Conditions given by the test.
struct Conditions {
    low_power: Option<bool>,
}

impl BackgroundConditions for Conditions {
    fn low_power(&self) -> Option<bool> {
        self.low_power
    }
    fn on_battery(&self) -> Option<bool> {
        None
    }
    fn constrained_network(&self) -> Option<bool> {
        None
    }
    fn expensive_network(&self) -> Option<bool> {
        None
    }
}

fn sized(id: &str, mailboxes: &[&str], received_at: i64, size: u64) -> EmailSummary {
    let mut e = email(id, mailboxes, Some(received_at), false);
    e.size = size;
    e
}

fn step<S: Store>(
    work: &mut Background,
    backend: &mut Fetching,
    store: &S,
    account: AccountId,
    focus: Option<MailboxId>,
) -> Step {
    now(work.step(
        backend,
        store,
        account,
        focus,
        None,
        &UnknownConditions,
        NOW,
    ))
    .unwrap()
}

/// Steps until the account is done, at most `max` times.
fn run_to_done<S: Store>(
    work: &mut Background,
    backend: &mut Fetching,
    store: &S,
    account: AccountId,
    max: usize,
) -> Vec<Step> {
    let mut steps = Vec::new();
    for _ in 0..max {
        let s = step(work, backend, store, account, None);
        steps.push(s);
        if s == Step::Done {
            return steps;
        }
    }
    panic!("not done after {max} steps: {steps:?}");
}

/// Marks every folder of the account as not listed yet, as after the
/// upgrade to schema version 19, since the scripted first sync lists every
/// folder to the end.
fn unlisted<S: Store>(store: &S, account: AccountId) {
    for m in store.mailboxes(account).unwrap() {
        store.set_mailbox_backfill(m.id, None, false).unwrap();
    }
}

fn body_of<S: Store>(store: &S, account: AccountId, remote: &str) -> bool {
    let id = store
        .email_by_remote(account, &rid(remote))
        .unwrap()
        .unwrap();
    store.raw_body(id).unwrap().is_some()
}

/// The order of work of D49, after recent mail (D109): the Inbox's first
/// page and the bodies of the Inbox's last 7 days, even with another folder
/// open; then the open folder's (or the Inbox's) header backfill; bodies of
/// the last 7 days; the other folders' backfill; bodies within the window;
/// then nothing. Junk-only and Deleted Items-only mail, mail outside the
/// window and mail over 5 MB are not prefetched.
pub fn background_work_follows_the_designed_order<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Fetching::new(vec![
        sized("i1", &["a"], NOW - DAY, 1_000),
        sized("i2", &["a"], NOW - 10 * DAY, 1_000),
        sized("i3", &["a"], NOW - 200 * DAY, 1_000),
        sized("i4", &["a"], NOW - 2 * DAY, 6 * 1024 * 1024),
        sized("s1", &["s"], NOW - 2 * DAY, 1_000),
        sized("p1", &["p"], NOW - 20 * DAY, 1_000),
        sized("t1", &["t"], NOW - DAY, 1_000),
    ]);
    now(sync_account(&mut backend, store, account)).unwrap();
    unlisted(store, account);
    let mut work = Background::new();
    let inbox = local(store, account, "a");
    let projects = local(store, account, "p");

    // Recent mail first, whatever folder is open: the Inbox's first page.
    let first = step(&mut work, &mut backend, store, account, Some(projects));
    assert!(
        matches!(first, Step::Backfill { mailbox, done: true, recent: true, .. } if mailbox == inbox),
        "{first:?}"
    );
    // Then the Inbox's bodies of the last 7 days, and no other folder's.
    let second = step(&mut work, &mut backend, store, account, Some(projects));
    assert!(
        matches!(
            second,
            Step::Bodies {
                stored: 1,
                bytes: 1_000,
                recent: true,
                ..
            }
        ),
        "{second:?}"
    );
    assert_eq!(backend.batches, [vec![rid("i1")]]);
    // The open folder comes next.
    let third = step(&mut work, &mut backend, store, account, Some(projects));
    assert!(
        matches!(third, Step::Backfill { mailbox, done: true, recent: false, .. } if mailbox == projects),
        "{third:?} {projects:?}"
    );
    // Bodies of the last 7 days, newest first, before the other folders.
    let fourth = step(&mut work, &mut backend, store, account, None);
    assert!(
        matches!(
            fourth,
            Step::Bodies {
                stored: 1,
                bytes: 1_000,
                evicted: 0,
                recent: false,
                ..
            }
        ),
        "{fourth:?}"
    );
    assert_eq!(backend.batches[1], [rid("s1")]);
    // Sent and Deleted Items are listed next.
    for _ in 0..2 {
        assert!(matches!(
            step(&mut work, &mut backend, store, account, None),
            Step::Backfill { done: true, .. }
        ));
    }
    // Then the rest of the window.
    let rest = step(&mut work, &mut backend, store, account, None);
    assert!(matches!(rest, Step::Bodies { stored: 2, .. }), "{rest:?}");
    assert_eq!(backend.batches[2], [rid("i2"), rid("p1")]);
    assert_eq!(
        step(&mut work, &mut backend, store, account, None),
        Step::Done
    );
    assert!(!body_of(store, account, "i3"), "outside the window");
    assert!(!body_of(store, account, "i4"), "over 5 MB");
    assert!(!body_of(store, account, "t1"), "only in Deleted Items");
    // A stored body is searchable as one opened would be.
    let i1 = store.email_by_remote(account, &rid("i1")).unwrap().unwrap();
    assert!(
        store
            .raw_body(i1)
            .unwrap()
            .unwrap()
            .starts_with(b"Subject: i1")
    );
}

/// The cache stays within its limit (D49): a batch is cut to what fits;
/// with the window full the prefetch stops at a cut instead of evicting
/// newer bodies; a body opened outside the window is evicted first; new
/// mail evicts the oldest body inside the window, which is not fetched
/// again.
pub fn prefetch_keeps_the_cache_within_its_limit<S: Store>(store: &S) {
    let account = account(store);
    let size = 300_000;
    let mut backend = Fetching::new(vec![
        sized("n1", &["a"], NOW - DAY, size),
        sized("n2", &["a"], NOW - 2 * DAY, size),
        sized("n3", &["a"], NOW - 3 * DAY, size),
        sized("n4", &["a"], NOW - 4 * DAY, size),
        sized("n5", &["a"], NOW - 5 * DAY, size),
        sized("old", &["a"], NOW - 400 * DAY, size),
    ]);
    now(sync_account(&mut backend, store, account)).unwrap();
    // 1 MiB: three bodies fit.
    store.set_body_policy(account, 3, 1).unwrap();
    let limit = 1024 * 1024;
    let mut work = Background::new();
    run_to_done(&mut work, &mut backend, store, account, 20);
    assert_eq!(backend.batches, [vec![rid("n1"), rid("n2"), rid("n3")]]);
    assert!(store.body_usage(account).unwrap() <= limit);
    assert!(!body_of(store, account, "n4") && !body_of(store, account, "n5"));
    assert_eq!(store.body_policy(account).unwrap().cut, Some(NOW - 4 * DAY));

    // The user opens an old message: over the limit, it goes first.
    let old = store
        .email_by_remote(account, &rid("old"))
        .unwrap()
        .unwrap();
    now(raw_message(&mut backend, store, old, NOW)).unwrap();
    store.set_body_opened(old, NOW).unwrap();
    assert!(store.body_usage(account).unwrap() > limit);
    let s = step(&mut work, &mut backend, store, account, None);
    assert!(matches!(s, Step::Bodies { evicted: 1, .. }), "{s:?}");
    assert!(!body_of(store, account, "old"));
    assert!(body_of(store, account, "n3"));

    // New mail: the oldest body inside the window makes room for it.
    let n0 = sized("n0", &["a"], NOW - 3_600, size);
    backend.paged.inner.emails.push(n0.clone());
    store.upsert_emails(account, &[n0]).unwrap();
    run_to_done(&mut work, &mut backend, store, account, 20);
    assert!(body_of(store, account, "n0") && body_of(store, account, "n1"));
    assert!(body_of(store, account, "n2"));
    assert!(!body_of(store, account, "n3"), "evicted for newer mail");
    assert_eq!(store.body_policy(account).unwrap().cut, Some(NOW - 3 * DAY));
    assert_eq!(backend.batches.len(), 2, "n3 is not fetched again");
    assert!(store.body_usage(account).unwrap() <= limit);
}

/// A message the server no longer returns is not asked for again until the
/// next sync, so the background does not spin on it.
pub fn prefetch_skips_what_the_server_no_longer_has_until_a_sync<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Fetching::new(vec![
        sized("n1", &["a"], NOW - DAY, 100),
        sized("n2", &["a"], NOW - 2 * DAY, 100),
    ]);
    now(sync_account(&mut backend, store, account)).unwrap();
    backend.gone.push(rid("n1"));
    let mut work = Background::new();
    run_to_done(&mut work, &mut backend, store, account, 20);
    assert_eq!(backend.batches, [vec![rid("n1"), rid("n2")]]);
    assert!(body_of(store, account, "n2") && !body_of(store, account, "n1"));
    work.synced();
    backend.gone.clear();
    run_to_done(&mut work, &mut backend, store, account, 20);
    assert_eq!(backend.batches[1], [rid("n1")]);
    assert!(body_of(store, account, "n1"));

    // A message whose download fails: the batch fails, the next tries one
    // message, and that one is left until the next sync, so it does not
    // hold up the others.
    for (id, at) in [("f1", NOW - 3_600), ("f2", NOW - 7_200)] {
        let e = sized(id, &["a"], at, 100);
        backend.paged.inner.emails.push(e.clone());
        store.upsert_emails(account, &[e]).unwrap();
    }
    backend.failing.push(rid("f1"));
    backend.batches.clear();
    let failed = now(work.step(
        &mut backend,
        store,
        account,
        None,
        None,
        &UnknownConditions,
        NOW,
    ));
    assert!(failed.is_err());
    let failed = now(work.step(
        &mut backend,
        store,
        account,
        None,
        None,
        &UnknownConditions,
        NOW,
    ));
    assert!(failed.is_err());
    run_to_done(&mut work, &mut backend, store, account, 20);
    assert_eq!(
        backend.batches,
        [vec![rid("f1"), rid("f2")], vec![rid("f1")], vec![rid("f2")]]
    );
    assert!(body_of(store, account, "f2") && !body_of(store, account, "f1"));
}

/// Under Low Power Mode nothing runs but the backfill of the folder the user
/// scrolled to the end of (D49, "Throttling").
pub fn paused_conditions_leave_only_the_demanded_folder<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Fetching::new(vec![
        sized("n1", &["a"], NOW - DAY, 100),
        sized("p1", &["p"], NOW - DAY, 100),
    ]);
    now(sync_account(&mut backend, store, account)).unwrap();
    unlisted(store, account);
    let projects = local(store, account, "p");
    let low = Conditions {
        low_power: Some(true),
    };
    let mut work = Background::new();
    let paused = now(work.step(&mut backend, store, account, None, None, &low, NOW)).unwrap();
    assert_eq!(paused, Step::Paused(PauseReason::LowPower));
    assert!(backend.paged.listed.is_empty() && backend.batches.is_empty());
    let demanded = now(work.step(
        &mut backend,
        store,
        account,
        Some(projects),
        Some(projects),
        &low,
        NOW,
    ))
    .unwrap();
    assert!(matches!(demanded, Step::Backfill { mailbox, done: true, .. } if mailbox == projects));
    // Complete now: paused again.
    let again = now(work.step(
        &mut backend,
        store,
        account,
        Some(projects),
        Some(projects),
        &low,
        NOW,
    ))
    .unwrap();
    assert_eq!(again, Step::Paused(PauseReason::LowPower));
    assert!(backend.batches.is_empty());
    // Unknown counts as no.
    let off = Conditions { low_power: None };
    assert!(matches!(
        now(work.step(&mut backend, store, account, None, None, &off, NOW)).unwrap(),
        Step::Backfill { .. }
    ));
}

/// An account that downloads its mail (POP3) has no background work, and
/// its bodies, the only copy, are never evicted (D49).
pub fn downloading_accounts_have_no_background_work<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Fetching::new(vec![sized("n1", &["a"], NOW - DAY, 100)]);
    backend.downloads = true;
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store.set_mail_state(account, Some("s1")).unwrap();
    store
        .upsert_emails(account, &[sized("n1", &["a"], NOW - 400 * DAY, 100)])
        .unwrap();
    let n1 = store.email_by_remote(account, &rid("n1")).unwrap().unwrap();
    store.set_raw_body(n1, &[b'x'; 100], 0).unwrap();
    store.set_body_policy(account, 1, 0).unwrap();
    let before = store.body_usage(account).unwrap();
    let mut work = Background::new();
    assert!(matches!(
        now(work.step(
            &mut backend,
            store,
            account,
            None,
            None,
            &UnknownConditions,
            NOW
        )),
        Err(nomailer_core::sync::SyncError::Unsupported(_))
    ));
    assert_eq!(before, 100);
    assert_eq!(store.body_usage(account).unwrap(), before);
    assert!(backend.batches.is_empty());
}

pub fn per_mailbox_sync_keeps_a_state_per_mailbox<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Scripted {
        caps: MailCapabilities {
            mailboxes: true,
            email_in_several_mailboxes: false,
            sync_scope: SyncScopeKind::PerMailbox,
            change_tracking: ChangeTracking::ExactExceptRemovals,
            custom_keywords: false,
            stable_mailbox_ids: false,
            server_preview: false,
            server_threads: false,
            server_search: false,
            list_by_date: false,
            list_ids: false,
        },
        mailboxes: vec![
            mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
            mailbox("h", "Projects", None),
        ],
        emails: vec![
            email("e1", &["a"], Some(100), true),
            email("e2", &["a"], Some(200), false),
            email("f1", &["h"], Some(150), false),
            email("f2", &["h"], Some(160), false),
        ],
        changes: VecDeque::new(),
    };
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert!(report.full);
    assert_eq!(report.stored, 4);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    assert_eq!(
        store.mailbox_sync_state(inbox).unwrap().as_deref(),
        Some("s1")
    );
    assert_eq!(
        store.mailbox_sync_state(projects).unwrap().as_deref(),
        Some("s1")
    );

    // The user moves f1 into the Inbox; the change waits in the queue.
    let f1 = store.emails_by_remote(account, &[rid("f1")]).unwrap()[0].id;
    queue::move_email(store, &TestClock, f1, Some(projects), inbox).unwrap();

    // The Inbox: e3 is new, e2 changed, e1 is gone (removals as the present
    // set), and an update of an email the store does not hold is fetched:
    // with precise change tracking it may be one that lost \Deleted after
    // it was removed here. Projects:
    // its UIDVALIDITY changed, so it is listed again.
    backend.emails.retain(|e| e.id != rid("e1"));
    backend.emails.push(email("e3", &["a"], Some(300), false));
    backend.emails.push(email("old", &["a"], Some(1), false));
    backend.emails[0]
        .keywords
        .insert(Keyword::new(Keyword::FLAGGED));
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: vec![rid("e3")],
        updated: vec![rid("e2"), rid("old")],
        removed: Removed::AllExcept(vec![rid("e2"), rid("old")]),
        new_state: SyncToken("s2".into()),
    }));
    backend.changes.push_back(ChangesOutcome::Reset {
        new_state: SyncToken("s9".into()),
    });
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert!(report.full, "a mailbox was listed again");
    let mut inbox_rows = subjects(
        &store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap(),
    );
    inbox_rows.sort();
    // f1 stays in the Inbox while its move waits, although the server
    // still has it in Projects under its old id.
    assert_eq!(
        inbox_rows,
        ["Subject e2", "Subject e3", "Subject f1", "Subject old"]
    );
    let e2 = store.emails_by_remote(account, &[rid("e2")]).unwrap()[0].id;
    assert!(
        store
            .email(e2)
            .unwrap()
            .unwrap()
            .keywords
            .contains(&Keyword::new(Keyword::FLAGGED))
    );
    assert_eq!(
        store.mailbox_sync_state(inbox).unwrap().as_deref(),
        Some("s2")
    );
    // Listed again from the state taken before the listing.
    assert_eq!(
        store.mailbox_sync_state(projects).unwrap().as_deref(),
        Some("s1")
    );
    assert_eq!(
        subjects(
            &store
                .emails_in_mailbox(projects, nomailer_core::model::ListSort::default(), 0, 10)
                .unwrap()
        ),
        ["Subject f2"]
    );
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some(nomailer_core::sync::PER_MAILBOX_STATE)
    );
}

pub fn a_scan_refetches_only_the_stored_window<S: Store>(store: &S) {
    let account = account(store);
    let mut backend = Scripted {
        caps: MailCapabilities {
            mailboxes: true,
            email_in_several_mailboxes: false,
            sync_scope: SyncScopeKind::PerMailbox,
            change_tracking: ChangeTracking::Scan,
            custom_keywords: false,
            stable_mailbox_ids: false,
            server_preview: false,
            server_threads: false,
            server_search: false,
            list_by_date: false,
            list_ids: false,
        },
        mailboxes: vec![mailbox("a", "Inbox", Some(MailboxRole::Inbox))],
        emails: vec![email("e1", &["a"], Some(100), true)],
        changes: VecDeque::new(),
    };
    now(sync_account(&mut backend, store, account)).unwrap();
    // An older email the store never listed is "possibly updated" in a scan,
    // like every email present; it is not pulled into the store.
    backend.emails.push(email("old", &["a"], Some(1), true));
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: Vec::new(),
        updated: vec![rid("old"), rid("e1")],
        removed: Removed::AllExcept(vec![rid("old"), rid("e1")]),
        new_state: SyncToken("s2".into()),
    }));
    let report = now(sync_account(&mut backend, store, account)).unwrap();
    assert_eq!((report.stored, report.removed), (1, 0));
    assert!(
        store
            .emails_by_remote(account, &[rid("old")])
            .unwrap()
            .is_empty()
    );
}

pub fn recent_senders_are_newest_first_and_unique<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    let from = |mut e: EmailSummary, name: &str, address: &str| {
        e.from = vec![EmailAddress {
            name: Some(name.into()),
            email: address.into(),
        }];
        e
    };
    store
        .upsert_emails(
            account,
            &[
                from(email("e1", &["a"], Some(1), true), "Old", "Dan@example.org"),
                from(email("e2", &["a"], Some(3), true), "Dan", "dan@example.org"),
                from(email("e3", &["a"], Some(2), true), "Eve", "eve@example.org"),
            ],
        )
        .unwrap();
    let senders = store.recent_senders(account, 10).unwrap();
    let addresses: Vec<_> = senders.iter().map(|a| a.email.as_str()).collect();
    assert_eq!(addresses, ["dan@example.org", "eve@example.org"]);
    assert_eq!(senders[0].name.as_deref(), Some("Dan"));
    assert_eq!(store.recent_senders(account, 1).unwrap().len(), 1);
    assert!(store.recent_senders(other, 10).unwrap().is_empty());
}

pub fn recent_correspondents_count_senders_and_recipients<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    let who = |name: &str, address: &str| EmailAddress {
        name: Some(name.into()),
        email: address.into(),
    };
    let mail = |mut e: EmailSummary, from: EmailAddress, to: Vec<EmailAddress>| {
        e.from = vec![from];
        e.to = to;
        e
    };
    store
        .upsert_emails(
            account,
            &[
                mail(
                    email("e1", &["a"], Some(1), true),
                    who("Old", "Dan@example.org"),
                    vec![who("Me", "me@example.test")],
                ),
                mail(
                    email("e2", &["a"], Some(3), true),
                    who("Me", "me@example.test"),
                    vec![
                        who("Eve", "eve@example.org"),
                        who("Eve again", "EVE@example.org"),
                    ],
                ),
                mail(
                    email("e3", &["a"], Some(2), true),
                    who("Me", "me@example.test"),
                    vec![who("Eve", "eve@example.org")],
                ),
            ],
        )
        .unwrap();
    let got = store.recent_correspondents(account, 10).unwrap();
    let rows: Vec<(String, u32, i64)> = got
        .iter()
        .map(|c| (c.address.email.to_lowercase(), c.count, c.last_at))
        .collect();
    // Newest address first; an address named twice in one email counts once.
    assert_eq!(
        rows,
        [
            ("me@example.test".to_owned(), 3, 3),
            ("eve@example.org".to_owned(), 2, 3),
            ("dan@example.org".to_owned(), 1, 1),
        ]
    );
    assert_eq!(got[1].address.name.as_deref(), Some("Eve"));
    assert_eq!(store.recent_correspondents(account, 1).unwrap().len(), 2);
    assert!(store.recent_correspondents(other, 10).unwrap().is_empty());
}

pub fn dismissed_suggestions_are_kept_per_account<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    assert!(store.dismissed_suggestions(account).unwrap().is_empty());
    store
        .dismiss_suggestion(account, " Dan@Example.org ", 10)
        .unwrap();
    store
        .dismiss_suggestion(account, "dan@example.org", 20)
        .unwrap();
    store
        .dismiss_suggestion(account, "eve@example.org", 5)
        .unwrap();
    let mut got = store.dismissed_suggestions(account).unwrap();
    got.sort();
    assert_eq!(
        got,
        [
            ("dan@example.org".to_owned(), 20),
            ("eve@example.org".to_owned(), 5)
        ]
    );
    assert!(store.dismissed_suggestions(other).unwrap().is_empty());
    // An account that does not exist keeps nothing.
    store
        .dismiss_suggestion(AccountId(9999), "x@example.org", 1)
        .unwrap();
    assert!(
        store
            .dismissed_suggestions(AccountId(9999))
            .unwrap()
            .is_empty()
    );
}

pub fn emails_are_found_by_sender_or_recipient_address<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let other = with_mailboxes(store);
    let person = |address: &str| EmailAddress {
        name: None,
        email: address.into(),
    };
    let mut sent = email("e1", &["a"], Some(1), true);
    sent.from = vec![person("me@example.test")];
    sent.to = vec![person("Dan@Example.org"), person("eve@example.org")];
    let mut received = email("e2", &["a"], Some(3), true);
    received.from = vec![person("dan@example.org")];
    let mut unrelated = email("e3", &["a"], Some(2), true);
    unrelated.from = vec![person("fay@example.org")];
    unrelated.to = vec![person("me@example.test")];
    let mut mine = email("e4", &["a"], Some(4), true);
    mine.from = vec![person("dan@example.org")];
    store
        .upsert_emails(account, &[sent, received, unrelated])
        .unwrap();
    store.upsert_emails(other, &[mine]).unwrap();

    let ids = |list: Vec<nomailer_core::model::EmailListItem>| -> Vec<Option<String>> {
        list.into_iter().map(|e| e.subject).collect()
    };
    let dan = vec!["dan@example.org".to_owned()];
    // Newest first, case-insensitive, From and To both count, other accounts do not.
    assert_eq!(
        ids(store.emails_with_addresses(account, &dan, 10).unwrap()),
        [Some("Subject e2".to_owned()), Some("Subject e1".to_owned())]
    );
    let both = vec!["dan@example.org".to_owned(), "FAY@example.org".to_owned()];
    assert_eq!(
        store
            .emails_with_addresses(account, &both, 10)
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        store
            .emails_with_addresses(account, &both, 2)
            .unwrap()
            .len(),
        2
    );
    assert!(
        store
            .emails_with_addresses(account, &[], 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .emails_with_addresses(account, &["nobody@example.org".to_owned()], 10)
            .unwrap()
            .is_empty()
    );

    // An update that changes the recipients moves the email between addresses.
    let mut changed = email("e1", &["a"], Some(1), true);
    changed.from = vec![person("me@example.test")];
    changed.to = vec![person("eve@example.org")];
    store.upsert_emails(account, &[changed]).unwrap();
    assert_eq!(
        store
            .emails_with_addresses(account, &dan, 10)
            .unwrap()
            .len(),
        1
    );
    // A removed email is gone from the lookup.
    store
        .remove_emails(account, &[RemoteEmailId("e2".into())])
        .unwrap();
    assert!(
        store
            .emails_with_addresses(account, &dan, 10)
            .unwrap()
            .is_empty()
    );
}

struct TestClock;

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        1_000
    }

    async fn sleep(&self, _: std::time::Duration) {}
}

pub fn rules_run_on_stored_mail_through_the_queue<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    let mut invoice = email("e1", &["a"], Some(3), false);
    invoice.subject = Some("Invoice 7".into());
    invoice.has_attachment = true;
    let mut other = email("e2", &["a"], Some(2), false);
    other.subject = Some("INVOICE 8 reminder".into());
    other.to = vec![EmailAddress {
        name: None,
        email: "team@example.test".into(),
    }];
    let hello = email("e3", &["a"], Some(1), false);
    store
        .upsert_emails(account, &[invoice, other, hello])
        .unwrap();
    let rule = |conditions| Rule {
        name: "r".into(),
        enabled: true,
        conditions,
        mark_read: true,
        flag: true,
        disposition: Disposition::MoveTo("Projects".into()),
        stop: false,
    };
    let subject = Condition::Contains {
        field: Field::Subject,
        text: "invoice".into(),
    };
    // Counting reads the store only.
    let both = rule(vec![subject.clone()]);
    assert_eq!(queue::rule_matches(store, inbox, &both).unwrap().len(), 2);
    let narrow = rule(vec![subject.clone(), Condition::HasAttachment]);
    assert_eq!(queue::rule_matches(store, inbox, &narrow).unwrap().len(), 1);
    let to = rule(vec![Condition::Contains {
        field: Field::To,
        text: "TEAM@".into(),
    }]);
    assert_eq!(queue::rule_matches(store, inbox, &to).unwrap().len(), 1);
    let cc = rule(vec![Condition::Contains {
        field: Field::Cc,
        text: "x".into(),
    }]);
    assert!(queue::rule_matches(store, inbox, &cc).is_err());
    assert_eq!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        3
    );

    let run = queue::run_rule(store, &TestClock, inbox, &both).unwrap();
    assert_eq!((run.matched, run.changed, run.failed), (2, 2, 0));
    // The changes were queued and applied locally, like changes made by hand.
    let moved = store
        .emails_in_mailbox(projects, nomailer_core::model::ListSort::default(), 0, 10)
        .unwrap();
    assert_eq!(moved.len(), 2);
    assert!(moved.iter().all(|e| !e.is_unread() && e.is_flagged()));
    assert_eq!(
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        1
    );
    // Running again finds nothing left in the folder.
    assert_eq!(queue::rule_matches(store, inbox, &both).unwrap().len(), 0);
}

/// The lookups behind local threading (card p5-07): by message id, by
/// reference, by thread id, by base subject within a date range, and the
/// unthreaded emails newest first; each email once, and only the account's.
pub fn threading_rows_are_selected_by_id_reference_thread_and_subject<S: Store>(store: &S) {
    use nomailer_core::shell::persistence::{SubjectWindow, ThreadingLookup};
    let account = with_mailboxes(store);
    let other = store
        .create_account(&NewAccount {
            name: "bob@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    store
        .replace_mailboxes(other, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                reply("p", &[], "Plan", 100),
                reply("q", &["p"], "Re: Plan", 200),
                threaded(reply("r", &[], "[team] Re: Plan", 5_000), "T"),
                reply("s", &[], "Other", 300),
            ],
        )
        .unwrap();
    store
        .upsert_emails(other, &[reply("p", &[], "Plan", 100)])
        .unwrap();
    let pick = |lookup: ThreadingLookup| -> Vec<String> {
        let mut found: Vec<String> = store
            .threading_rows(account, &lookup)
            .unwrap()
            .into_iter()
            .map(|r| r.message_id.unwrap())
            .collect();
        found.sort();
        found
    };
    // By message id and by reference.
    assert_eq!(
        pick(ThreadingLookup {
            ids: vec!["p@example.test".into()],
            ..Default::default()
        }),
        ["p@example.test", "q@example.test"]
    );
    // By thread id.
    assert_eq!(
        pick(ThreadingLookup {
            thread_ids: vec!["T".into()],
            ..Default::default()
        }),
        ["r@example.test"]
    );
    // By base subject (prefixes and blobs removed, case ignored) and date.
    assert_eq!(
        pick(ThreadingLookup {
            subjects: vec![SubjectWindow {
                base: "plan".into(),
                from: 0,
                to: 1_000,
            }],
            ..Default::default()
        }),
        ["p@example.test", "q@example.test"]
    );
    // Unthreaded emails, newest first, limited; the union has no repeats.
    let rows = store
        .threading_rows(
            account,
            &ThreadingLookup {
                unthreaded: 2,
                ids: vec!["s@example.test".into()],
                ..Default::default()
            },
        )
        .unwrap();
    let mut ids: Vec<String> = rows.iter().map(|r| r.message_id.clone().unwrap()).collect();
    ids.sort();
    assert_eq!(ids, ["q@example.test", "s@example.test"]);
    let q = rows.iter().find(|r| r.references.len() == 1).unwrap();
    assert_eq!(q.references, ["p@example.test"]);
    assert_eq!(q.subject.as_deref(), Some("Re: Plan"));
    assert_eq!(q.received_at, Some(200));

    // Thread ids are set for the account's emails only.
    let p_other = store.email_by_remote(other, &rid("p")).unwrap().unwrap();
    let p = store.email_by_remote(account, &rid("p")).unwrap().unwrap();
    store
        .set_thread_ids(account, &[(p, "X".into()), (p_other, "X".into())])
        .unwrap();
    assert_eq!(thread_of(store, account, "p").as_deref(), Some("X"));
    assert_eq!(thread_of(store, other, "p"), None);
    // A summary without a thread id keeps the stored one.
    store
        .upsert_emails(account, &[reply("p", &[], "Plan", 100)])
        .unwrap();
    assert_eq!(thread_of(store, account, "p").as_deref(), Some("X"));
}

/// Local threading over the store as mail arrives in any order (card
/// p5-07): a late root joins its replies, a late message merges two
/// threads, and the subject joins an orphaned reply to the nearest original
/// without joining two originals.
pub fn local_threading_joins_and_merges_threads_as_mail_arrives<S: Store>(store: &S) {
    use nomailer_core::thread::thread_pending;
    let account = with_mailboxes(store);
    let day = 24 * 60 * 60;
    let t0 = 1_800_000_000;

    // Replies first; their root is missing.
    store
        .upsert_emails(
            account,
            &[
                reply("b", &["a"], "Re: Plan", t0 + day),
                reply("c", &["a", "b"], "Re: Plan", t0 + 2 * day),
            ],
        )
        .unwrap();
    assert_eq!(thread_pending(store, account).unwrap(), 2);
    assert_eq!(
        thread_of(store, account, "b"),
        thread_of(store, account, "c")
    );
    assert_eq!(
        thread_of(store, account, "b").as_deref(),
        Some("b@example.test")
    );
    // Nothing is left to do.
    assert_eq!(thread_pending(store, account).unwrap(), 0);

    // The root arrives late: the thread is renamed after it.
    store
        .upsert_emails(account, &[reply("a", &[], "Plan", t0)])
        .unwrap();
    assert_eq!(thread_pending(store, account).unwrap(), 3);
    for id in ["a", "b", "c"] {
        assert_eq!(
            thread_of(store, account, id).as_deref(),
            Some("a@example.test"),
            "{id}"
        );
    }
    let a = store.email_by_remote(account, &rid("a")).unwrap().unwrap();
    assert_eq!(store.conversation_of(a).unwrap().len(), 3);

    // Two threads, then a message that links them.
    store
        .upsert_emails(
            account,
            &[
                reply("x", &[], "Budget", t0 + 10 * day),
                reply("y", &["m"], "Numbers attached", t0 + 12 * day),
            ],
        )
        .unwrap();
    thread_pending(store, account).unwrap();
    assert_ne!(
        thread_of(store, account, "x"),
        thread_of(store, account, "y")
    );
    store
        .upsert_emails(account, &[reply("m", &["x"], "Re: Budget", t0 + 11 * day)])
        .unwrap();
    thread_pending(store, account).unwrap();
    for id in ["x", "m", "y"] {
        assert_eq!(
            thread_of(store, account, id).as_deref(),
            Some("x@example.test"),
            "{id}"
        );
    }

    // Two originals named "Hello" stay apart; an orphaned reply joins the
    // nearer one; a reply outside the window joins neither.
    store
        .upsert_emails(
            account,
            &[
                reply("h1", &[], "Hello", t0),
                reply("h2", &[], "Hello", t0 + 20 * day),
                reply("h3", &[], "RE: Hello", t0 + 21 * day),
                reply("h4", &[], "Re: Hello", t0 + 90 * day),
            ],
        )
        .unwrap();
    thread_pending(store, account).unwrap();
    let h = |id| thread_of(store, account, id).unwrap();
    assert_ne!(h("h1"), h("h2"));
    assert_eq!(h("h3"), h("h2"));
    assert_ne!(h("h4"), h("h2"));
    assert_ne!(h("h4"), h("h1"));
    // The other threads were not disturbed.
    assert_eq!(h("a"), "a@example.test");
    assert_eq!(h("y"), "x@example.test");
}

/// What the store holds about a contact: messages by address, and events by
/// organizer or participant address (card p4-12).
pub fn a_contacts_mail_and_events_are_found_by_address<S: Store + PimStore>(store: &S) {
    use nomailer_core::backend::pim::{
        PimKind, RemoteCollection, RemoteCollectionId, RemoteObjectId,
    };
    use nomailer_core::pim::store::ServerWrite;
    use nomailer_core::pim::{index, related};
    use serde_json::{Map, Value, json};

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }
    fn collection(kind_name: &str) -> RemoteCollection {
        RemoteCollection {
            may_share: false,
            share_with: None,
            id: RemoteCollectionId(kind_name.into()),
            name: kind_name.into(),
            color: None,
            sort_order: 0,
            is_default: true,
            is_visible: true,
            may_write: true,
            may_delete: true,
        }
    }
    fn write(kind: PimKind, remote: &str, body: Map<String, Value>) -> ServerWrite {
        ServerWrite {
            local: None,
            remote_id: RemoteObjectId(remote.into()),
            uid: body["uid"].as_str().unwrap().to_owned(),
            index: index(kind, &body),
            body,
            collections: vec![RemoteCollectionId("b".into())],
        }
    }
    fn event(remote: &str, title: &str, start: &str, who: Value, extra: Value) -> ServerWrite {
        let mut body = map(
            json!({"@type": "Event", "uid": format!("uid-{remote}"), "title": title,
                   "start": start, "timeZone": "Etc/UTC", "duration": "PT1H",
                   "participants": who}),
        );
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            body.insert(k, v);
        }
        write(PimKind::Calendar, remote, body)
    }

    let account = with_mailboxes(store);
    store
        .replace_collections(account, PimKind::Calendar, &[collection("b")])
        .unwrap();
    store
        .replace_collections(account, PimKind::Contacts, &[collection("b")])
        .unwrap();
    let person = |address: &str| EmailAddress {
        name: None,
        email: address.into(),
    };
    let mut received = email("m1", &["a"], Some(5), true);
    received.from = vec![person("dan@example.org")];
    let mut sent = email("m2", &["a"], Some(7), true);
    sent.to = vec![person("DAN.alias@example.org")];
    let other = email("m3", &["a"], Some(9), true);
    store
        .upsert_emails(account, &[received, sent, other])
        .unwrap();

    let card = map(json!({"uid": "c-dan", "name": {"full": "Dan Example"},
        "emails": {"a": {"address": "Dan@example.org"}, "b": {"address": "dan.alias@example.org"}}}));
    let group = map(
        json!({"uid": "g", "kind": "group", "name": {"full": "Team"},
        "members": {"c-dan": true}}),
    );
    store
        .write_server_objects(
            account,
            PimKind::Contacts,
            &[
                write(PimKind::Contacts, "c", card),
                write(PimKind::Contacts, "g", group),
            ],
        )
        .unwrap();
    let find = |uid: &str| {
        store
            .objects_by_uid(account, PimKind::Contacts, &[uid.to_owned()])
            .unwrap()
            .remove(0)
            .id
    };
    let (dan, team) = (find("c-dan"), find("g"));

    let mail = related::recent_mail(store, dan, 10).unwrap();
    let subjects: Vec<_> = mail.iter().map(|e| e.subject.clone().unwrap()).collect();
    assert_eq!(subjects, ["Subject m2", "Subject m1"]);
    assert_eq!(related::recent_mail(store, dan, 1).unwrap().len(), 1);
    assert!(related::recent_mail(store, team, 10).unwrap().is_empty());

    let now = 1_803_859_200; // 2027-03-01T00:00:00Z
    let attendee = json!({"p": {"email": "DAN@example.org", "roles": {"attendee": true}}});
    store
        .write_server_objects(
            account,
            PimKind::Calendar,
            &[
                event(
                    "past",
                    "Past",
                    "2027-02-01T09:00:00",
                    attendee.clone(),
                    json!({}),
                ),
                event(
                    "soon",
                    "Soon",
                    "2027-03-10T09:00:00",
                    attendee.clone(),
                    json!({}),
                ),
                event(
                    "later",
                    "Later",
                    "2027-05-10T09:00:00",
                    json!({"p": {"email": "someone@example.org"}}),
                    json!({"organizerCalendarAddress": "mailto:dan.alias@example.org"}),
                ),
                event(
                    "not",
                    "Not Dan",
                    "2027-03-05T09:00:00",
                    json!({"p": {"email": "eve@example.org"}}),
                    json!({}),
                ),
                event(
                    "weekly",
                    "Weekly",
                    "2027-02-01T10:00:00",
                    attendee,
                    json!({"recurrenceRule": {"frequency": "weekly"}}),
                ),
            ],
        )
        .unwrap();
    let hits = related::upcoming_events(store, dan, now, "Etc/UTC", 10).unwrap();
    let titles: Vec<_> = hits.iter().map(|h| h.title.as_str()).collect();
    // The next occurrence of each event, nearest first; the past, other
    // people's events and (as organizer) the second address are decided here.
    assert_eq!(titles, ["Weekly", "Soon", "Later"]);
    assert_eq!(hits[0].start, 1_803_895_200); // Monday 2027-03-01T10:00:00Z
    assert!(hits[0].recurrence_id.is_some());
    assert_eq!(
        related::upcoming_events(store, dan, now, "Etc/UTC", 2)
            .unwrap()
            .len(),
        2
    );
    assert!(
        related::upcoming_events(store, team, now, "Etc/UTC", 10)
            .unwrap()
            .is_empty()
    );
}

// ---- folder and list housekeeping (card p4-19) ----------------------------------

/// Four emails in the Inbox with different senders, subjects, sizes and
/// flags; `x2` and `x3` arrive in the same second.
fn sortable<S: Store>(store: &S) -> (AccountId, MailboxId) {
    let account = with_mailboxes(store);
    let mut list = Vec::new();
    for (id, at, name, subject, size, flagged) in [
        ("x1", 100, "bob", "Re: Budget", 300, false),
        ("x2", 200, "Alice", "zebra", 100, true),
        ("x3", 200, "carol", "Fwd: apples", 200, false),
        ("x4", 50, "", "Minutes", 400, true),
    ] {
        let mut e = email(id, &["a"], Some(at), true);
        e.subject = Some(subject.into());
        e.size = size;
        e.from = vec![EmailAddress {
            name: (!name.is_empty()).then(|| name.to_owned()),
            email: format!(
                "{}@example.org",
                if name.is_empty() { "dave" } else { name }
            ),
        }];
        if flagged {
            e.keywords.insert(Keyword::new(Keyword::FLAGGED));
        }
        list.push(e);
    }
    store.upsert_emails(account, &list).unwrap();
    (account, local(store, account, "a"))
}

fn ids_sorted<S: Store>(
    store: &S,
    mailbox: MailboxId,
    key: SortKey,
    descending: bool,
) -> Vec<String> {
    let sort = ListSort {
        key,
        descending,
        ..ListSort::default()
    };
    let all = store.emails_in_mailbox(mailbox, sort, 0, 10).unwrap();
    // Pages read in the same order and never overlap.
    let mut paged = store.emails_in_mailbox(mailbox, sort, 0, 2).unwrap();
    paged.extend(store.emails_in_mailbox(mailbox, sort, 2, 2).unwrap());
    assert_eq!(all, paged);
    all.iter()
        .map(|e| e.subject.clone().unwrap_or_default())
        .map(|s| {
            match s.as_str() {
                "Re: Budget" => "x1",
                "zebra" => "x2",
                "Fwd: apples" => "x3",
                _ => "x4",
            }
            .to_owned()
        })
        .collect()
}

pub fn folder_lists_sort_by_every_key_in_both_directions<S: Store>(store: &S) {
    let (account, inbox) = sortable(store);
    let x = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Date, true),
        x(&["x3", "x2", "x1", "x4"])
    );
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Date, false),
        x(&["x4", "x1", "x2", "x3"])
    );
    // By the sender's name, or the address without one; lower case.
    assert_eq!(
        ids_sorted(store, inbox, SortKey::From, false),
        x(&["x2", "x1", "x3", "x4"])
    );
    assert_eq!(
        ids_sorted(store, inbox, SortKey::From, true),
        x(&["x4", "x3", "x1", "x2"])
    );
    // By the base subject: apples, budget, minutes, zebra.
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Subject, false),
        x(&["x3", "x1", "x4", "x2"])
    );
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Size, true),
        x(&["x4", "x1", "x3", "x2"])
    );
    // Flagged first, newest first among them.
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Flagged, true),
        x(&["x2", "x4", "x3", "x1"])
    );
    // A flag set later moves the email.
    store
        .apply_email_change(
            account,
            &rid("x1"),
            &EmailChange::Keyword {
                keyword: Keyword::new(Keyword::FLAGGED),
                set: true,
            },
        )
        .unwrap();
    assert_eq!(
        ids_sorted(store, inbox, SortKey::Flagged, true),
        x(&["x2", "x1", "x4", "x3"])
    );
}

pub fn folder_changes_apply_and_replace_waiting_ones<S: Store>(store: &S) {
    let account = account(store);
    let mut child = mailbox("c", "Child", None);
    child.parent = Some(RemoteMailboxId("h".into()));
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                child,
                mailbox("t", "Trash", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["a"], Some(100), false),
                email("e2", &["a"], Some(900), false),
                email("e3", &["h"], Some(100), false),
                email("e4", &["h", "a"], Some(100), true),
                email("e5", &["c"], Some(100), false),
                email("e6", &["t"], Some(100), false),
                email("e7", &["t", "a"], Some(100), true),
                email("e8", &["t"], Some(990), false),
            ],
        )
        .unwrap();
    let inbox = local(store, account, "a");
    let projects = local(store, account, "h");
    let trash = local(store, account, "t");
    let m = |id: &str| RemoteMailboxId(id.into());
    let stored = |id: &str| store.email_by_remote(account, &rid(id)).unwrap();

    // Rename, then move: the second update replaces the waiting first.
    let rename = MailboxChange::Update {
        mailbox: m("h"),
        name: "Clients".into(),
        parent: None,
    };
    store.queue_mailbox_change(account, &rename, 1).unwrap();
    let moved = MailboxChange::Update {
        mailbox: m("h"),
        name: "Clients".into(),
        parent: Some(m("t")),
    };
    store.queue_mailbox_change(account, &moved, 2).unwrap();
    let h = store.mailbox(projects).unwrap().unwrap();
    assert_eq!(
        (h.name.as_str(), h.parent.clone()),
        ("Clients", Some(m("t")))
    );
    assert_eq!(store.operations(account).unwrap().len(), 1);

    // Mark read: only mail received before the bound; counts follow.
    let read = MailboxChange::MarkRead {
        mailbox: m("a"),
        before: 500,
    };
    store.queue_mailbox_change(account, &read, 3).unwrap();
    store.queue_mailbox_change(account, &read, 4).unwrap();
    assert_eq!(store.operations(account).unwrap().len(), 2);
    let unread = |id: &str| {
        store
            .email(stored(id).unwrap())
            .unwrap()
            .unwrap()
            .is_unread()
    };
    assert!(!unread("e1") && unread("e2"));
    assert_eq!(store.mailbox(inbox).unwrap().unwrap().unread, Some(1));

    // Empty Trash before 500: e6 goes, e7 stays in the Inbox, e8 is newer.
    let empty = MailboxChange::Empty {
        mailbox: m("t"),
        before: 500,
        children: vec![m("c"), m("h")],
        emails: Vec::new(),
    };
    store.apply_mailbox_change(account, &empty).unwrap();
    store.apply_mailbox_change(account, &empty).unwrap();
    assert!(stored("e6").is_none());
    assert_eq!(
        store.email_mailboxes(stored("e7").unwrap()).unwrap(),
        [m("a")]
    );
    assert!(stored("e8").is_some());
    // The folders under Trash went with the mail only in them; e4 stays.
    assert!(store.mailbox(projects).unwrap().is_none());
    assert!(stored("e3").is_none() && stored("e5").is_none());
    assert_eq!(
        store.email_mailboxes(stored("e4").unwrap()).unwrap(),
        [m("a")]
    );
    let t = store.mailbox(trash).unwrap().unwrap();
    assert_eq!((t.total, t.unread), (Some(1), Some(1)));

    // Destroy, and folders the store does not know are skipped.
    store
        .apply_mailbox_change(
            account,
            &MailboxChange::Destroy {
                mailboxes: vec![m("nope"), m("t")],
                emails: Vec::new(),
            },
        )
        .unwrap();
    assert!(store.mailbox(trash).unwrap().is_none() && stored("e8").is_none());
    assert_eq!(
        store.email_mailboxes(stored("e7").unwrap()).unwrap(),
        [m("a")]
    );
    // The queued changes read back as queued.
    let kinds: Vec<_> = store
        .operations(account)
        .unwrap()
        .into_iter()
        .map(|o| o.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            OperationKind::ChangeMailbox { change: moved },
            OperationKind::ChangeMailbox { change: read }
        ]
    );
}

pub fn filters_select_by_recipient_subject_and_flag<S: Store>(store: &S) {
    let (account, _) = sortable(store);
    let mut to = email("y1", &["a"], Some(300), true);
    to.to = vec![EmailAddress {
        name: Some("Erin Vo".into()),
        email: "erin@example.net".into(),
    }];
    store.upsert_emails(account, &[to]).unwrap();
    let find = |f: SearchFilters| subjects(&store.search_emails(account, None, &f, 50).unwrap());
    assert_eq!(
        find(SearchFilters {
            to: Some("ERIN".into()),
            ..SearchFilters::default()
        }),
        ["Subject y1"]
    );
    assert_eq!(
        find(SearchFilters {
            subject: Some("apple".into()),
            ..SearchFilters::default()
        }),
        ["Fwd: apples"]
    );
    assert_eq!(
        find(SearchFilters {
            flagged: true,
            ..SearchFilters::default()
        }),
        ["zebra", "Minutes"]
    );
    // Parts of one filter must all match.
    assert_eq!(
        find(SearchFilters {
            from: Some("alice\u{0}example.org".into()),
            ..SearchFilters::default()
        }),
        ["zebra"]
    );
    assert!(
        find(SearchFilters {
            from: Some("alice\u{0}bob".into()),
            ..SearchFilters::default()
        })
        .is_empty()
    );
}

pub fn a_reply_keeps_its_source<S: Store>(store: &S) {
    let account = account(store);
    let mut new = new_draft(account, "r@example.test");
    new.source = Some(DraftSource {
        email: rid("e1"),
        keyword: Keyword::new(Keyword::FORWARDED),
    });
    let id = store.create_draft(&new).unwrap();
    assert_eq!(store.draft(id).unwrap().unwrap().source, new.source);
    let plain = store
        .create_draft(&new_draft(account, "p@example.test"))
        .unwrap();
    assert_eq!(store.draft(plain).unwrap().unwrap().source, None);
}

/// Categories and follow-up reminders (card p4-23): the keyword filter of
/// search and the keyword prefix query match whole keywords only.
pub fn keyword_filter_and_prefix_query_match_whole_keywords<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let tagged = |id: &str, at: i64, keywords: &[&str]| {
        let mut e = email(id, &["a"], Some(at), false);
        e.keywords = keywords.iter().map(|k| Keyword::new(k)).collect();
        e
    };
    store
        .upsert_emails(
            account,
            &[
                tagged("k1", 100, &["category:red", "$seen"]),
                tagged("k2", 200, &["category:red-team"]),
                tagged("k3", 300, &["$flagged", "followup:remind:20261123t0200z"]),
                tagged("k4", 400, &["xfollowup:remind:20261123t0200z"]),
                tagged("k5", 500, &[]),
            ],
        )
        .unwrap();
    let find = |k: &str| {
        subjects(
            &store
                .search_emails(
                    account,
                    None,
                    &SearchFilters {
                        keyword: Some(Keyword::new(k)),
                        ..SearchFilters::default()
                    },
                    50,
                )
                .unwrap(),
        )
    };
    assert_eq!(find("category:red"), ["Subject k1"]);
    assert_eq!(find("Category:Red-Team"), ["Subject k2"]);
    assert!(find("category:re").is_empty());
    let prefixed = |p: &str| subjects(&store.emails_with_keyword_prefix(account, p).unwrap());
    assert_eq!(prefixed("followup:remind:"), ["Subject k3"]);
    assert_eq!(prefixed("category:"), ["Subject k2", "Subject k1"]);
    assert!(prefixed("").is_empty());
    // Another account's mail is not listed.
    let other = store
        .create_account(&NewAccount {
            name: "bob".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    assert!(
        store
            .emails_with_keyword_prefix(other, "category:")
            .unwrap()
            .is_empty()
    );
}

/// The receipts a draft asks for (card p4-14) are kept when it is created,
/// saved and sent.
pub fn draft_receipts_are_kept<S: Store>(store: &S) {
    let account = account(store);
    let mut new = new_draft(account, "rc@example.test");
    new.content.receipts = ReceiptRequests {
        read: true,
        delivery: false,
    };
    let id = store.create_draft(&new).unwrap();
    let read = |id| store.draft(id).unwrap().unwrap().content.receipts;
    assert_eq!(read(id), new.content.receipts);
    let both = ReceiptRequests {
        read: true,
        delivery: true,
    };
    let mut c = content("Hello");
    c.receipts = both;
    assert!(store.save_draft(id, &c, 20).unwrap());
    assert_eq!(read(id), both);
    c.receipts = ReceiptRequests {
        read: false,
        delivery: true,
    };
    assert!(store.queue_send(id, &c, 30, None).unwrap());
    assert_eq!(read(id), c.receipts);
    let plain = store
        .create_draft(&new_draft(account, "p@example.test"))
        .unwrap();
    assert_eq!(read(plain), ReceiptRequests::default());
}

/// A read receipt is queued as an operation of its own, with every byte of
/// the raw message, and its checkpoint can be recorded and cleared.
pub fn reports_are_queued_with_their_checkpoint<S: Store>(store: &S) {
    let account = account(store);
    let report = PendingReport {
        email: rid("orig"),
        report: OutgoingReport {
            message_id: "mdn-1@example.test".into(),
            identity: Some(RemoteIdentityId("i1".into())),
            from: EmailAddress {
                name: Some("Alice".into()),
                email: "alice@example.test".into(),
            },
            to: vec![EmailAddress {
                name: None,
                email: "bob@example.test".into(),
            }],
            raw: b"Subject: Read\r\n\r\nTi\xe1\xba\xbfng Vi\xe1\xbb\x87t \xff\r\n".to_vec(),
        },
        checkpoint: None,
        unconfirmed: false,
    };
    store.queue_report(account, &report, 40).unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].state, OperationState::Pending);
    assert_eq!(ops[0].next_attempt_at, 40);
    assert_eq!(
        ops[0].kind,
        OperationKind::SendReport(Box::new(report.clone()))
    );
    assert_eq!(store.due_operations(40).unwrap().len(), 1);
    let checkpoint = WriteCheckpoint("c7".into());
    store
        .set_report_checkpoint(ops[0].id, Some(&checkpoint), true)
        .unwrap();
    let OperationKind::SendReport(stored) = &store.operations(account).unwrap()[0].kind else {
        panic!("not a report");
    };
    assert_eq!(stored.checkpoint, Some(checkpoint));
    assert!(stored.unconfirmed);
    assert_eq!(stored.report, report.report);
    store.set_report_checkpoint(ops[0].id, None, false).unwrap();
    let OperationKind::SendReport(stored) = &store.operations(account).unwrap()[0].kind else {
        panic!("not a report");
    };
    assert_eq!(stored.checkpoint, None);
    assert!(!stored.unconfirmed);
}

// ---- shared mailboxes, calendars and address books (cards p4-16, p4-17) ----

fn linked(remote: &str, name: &str, owner: Option<&str>) -> nomailer_core::model::LinkedAccount {
    nomailer_core::model::LinkedAccount {
        remote_account: remote.into(),
        name: name.into(),
        owner_email: owner.map(str::to_owned),
    }
}

pub fn linked_accounts_are_reconciled_and_go_with_their_parent<S: Store>(store: &S) {
    let parent = account(store);
    let other = account(store);
    let added = store
        .replace_linked_accounts(
            parent,
            &[
                linked("c", "Team Mailbox", Some("team@example.test")),
                linked("d", "Dana", None),
            ],
        )
        .unwrap();
    assert_eq!(added.len(), 2);
    let team = store.account(added[0]).unwrap().unwrap();
    assert_eq!(team.parent, Some(parent));
    assert_eq!(team.remote_account.as_deref(), Some("c"));
    assert_eq!(team.owner_email.as_deref(), Some("team@example.test"));
    assert_eq!(team.username, "alice@example.test");
    // The parent's password signs a linked account's requests.
    assert_eq!(
        team.secret_key(),
        store.account(parent).unwrap().unwrap().secret_key()
    );
    assert!(team.is_linked());

    // Mail stored for a linked account goes when access is withdrawn.
    store
        .replace_mailboxes(added[1], &[mailbox("x", "Shared", None)])
        .unwrap();
    let again = store
        .replace_linked_accounts(parent, &[linked("c", "Team", Some("team2@example.test"))])
        .unwrap();
    assert!(again.is_empty());
    // Withdrawn access is believed after the second session without it.
    store
        .replace_linked_accounts(parent, &[linked("c", "Team", Some("team2@example.test"))])
        .unwrap();
    let team = store.account(added[0]).unwrap().unwrap();
    assert_eq!(
        (team.name.as_str(), team.owner_email.as_deref()),
        ("Team", Some("team2@example.test"))
    );
    assert!(store.account(added[1]).unwrap().is_none());
    assert!(store.mailboxes(added[1]).unwrap().is_empty());

    // A linked account cannot have linked accounts of its own.
    assert!(
        store
            .replace_linked_accounts(added[0], &[linked("e", "E", None)])
            .unwrap()
            .is_empty()
    );
    // Removing the parent removes its linked accounts, not others.
    store.delete_account(parent).unwrap();
    assert!(store.account(added[0]).unwrap().is_none());
    let left: Vec<AccountId> = store.accounts().unwrap().iter().map(|a| a.id).collect();
    assert_eq!(left, vec![other]);
}

pub fn principals_are_kept_per_account<S: Store>(store: &S) {
    use nomailer_core::share::{Principal, PrincipalKind};
    let a = account(store);
    let b = account(store);
    let p = |id: &str, name: &str| Principal {
        id: id.into(),
        kind: PrincipalKind::Individual,
        name: name.into(),
        email: Some(format!("{id}@example.test")),
        description: None,
    };
    store
        .upsert_principals(a, &[p("g", "zed"), p("h", "Anna")])
        .unwrap();
    store
        .upsert_principals(
            a,
            &[Principal {
                kind: PrincipalKind::Location,
                ..p("h", "Room A")
            }],
        )
        .unwrap();
    let names: Vec<String> = store
        .principals(a)
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, vec!["Room A", "zed"]);
    assert_eq!(
        store.principals(a).unwrap()[0].kind,
        PrincipalKind::Location
    );
    assert!(store.principals(b).unwrap().is_empty());
    store.delete_account(a).unwrap();
    assert!(store.principals(a).unwrap().is_empty());
}

pub fn directory_listing_marks_principals<S: Store>(store: &S) {
    use nomailer_core::directory::{DirectoryInfo, DirectoryState};
    use nomailer_core::share::{Principal, PrincipalKind};
    let a = account(store);
    let p = |id: &str, kind| Principal {
        id: id.into(),
        kind,
        name: id.to_uppercase(),
        email: Some(format!("{id}@example.test")),
        description: Some(format!("about {id}")),
    };
    // A principal known only from a share is not in the directory.
    store
        .upsert_principals(a, &[p("s", PrincipalKind::Individual)])
        .unwrap();
    assert!(store.directory(a).unwrap().is_empty());
    assert_eq!(store.directory_state(a).unwrap(), None);
    store
        .replace_directory(
            a,
            &[
                p("r", PrincipalKind::Location),
                p("g", PrincipalKind::Group),
            ],
            true,
        )
        .unwrap();
    let ids = |l: Vec<Principal>| l.into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(store.directory(a).unwrap()), ["g", "r"]);
    assert_eq!(
        store.directory(a).unwrap()[1].description.as_deref(),
        Some("about r")
    );
    // A truncated listing adds without unmarking.
    store
        .replace_directory(a, &[p("s", PrincipalKind::Individual)], false)
        .unwrap();
    assert_eq!(ids(store.directory(a).unwrap()), ["g", "r", "s"]);
    // A complete one unmarks the rest but keeps them for share names.
    store
        .replace_directory(a, &[p("g", PrincipalKind::Group)], true)
        .unwrap();
    assert_eq!(ids(store.directory(a).unwrap()), ["g"]);
    assert_eq!(store.principals(a).unwrap().len(), 3);
    // Sharing a listed principal again keeps it listed.
    store
        .upsert_principals(a, &[p("g", PrincipalKind::Group)])
        .unwrap();
    assert_eq!(ids(store.directory(a).unwrap()), ["g"]);
    store
        .set_directory_state(a, DirectoryState::Refused, 5)
        .unwrap();
    store
        .set_directory_state(a, DirectoryState::Listed, 9)
        .unwrap();
    assert_eq!(
        store.directory_state(a).unwrap(),
        Some(DirectoryInfo {
            state: DirectoryState::Listed,
            refreshed_at: 9
        })
    );
    store.delete_account(a).unwrap();
    assert!(store.directory(a).unwrap().is_empty());
    assert_eq!(store.directory_state(a).unwrap(), None);
}

pub fn folder_access_is_stored_and_shares_are_queued<S: Store>(store: &S) {
    use nomailer_core::share::{self, MailboxAccess, SharePreset, ShareTarget};
    let account = account(store);
    let mut team = mailbox("h", "Team", None);
    team.access = Some(MailboxAccess::full());
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", None), team.clone()])
        .unwrap();
    let stored = store.mailboxes(account).unwrap();
    assert_eq!(stored[0].access, None);
    assert_eq!(stored[1].access, Some(MailboxAccess::full()));

    let reviewer = share::preset_rights(ShareTarget::Mailbox, SharePreset::Reviewer);
    let editor = share::preset_rights(ShareTarget::Mailbox, SharePreset::Editor);
    let change = |p: &str, r: Option<&share::Rights>| MailboxChange::Share {
        mailbox: RemoteMailboxId("h".into()),
        principal: p.into(),
        rights: r.cloned(),
    };
    store
        .queue_mailbox_change(account, &change("g", Some(&reviewer)), 1)
        .unwrap();
    store
        .queue_mailbox_change(account, &change("k", Some(&reviewer)), 2)
        .unwrap();
    // A newer change for the same person replaces the waiting one.
    store
        .queue_mailbox_change(account, &change("g", Some(&editor)), 3)
        .unwrap();
    let shares = |store: &S| {
        store.mailboxes(account).unwrap()[1]
            .access
            .clone()
            .and_then(|a| a.share_with)
            .unwrap_or_default()
    };
    assert_eq!(shares(store).get("g"), Some(&editor));
    assert_eq!(shares(store).len(), 2);
    let waiting: Vec<_> = store
        .operations(account)
        .unwrap()
        .into_iter()
        .filter_map(|o| match o.kind {
            OperationKind::ChangeMailbox { change } => Some(change),
            _ => None,
        })
        .collect();
    assert_eq!(
        waiting,
        vec![change("k", Some(&reviewer)), change("g", Some(&editor))]
    );
    let pending =
        share::pending_folder_shares(store, account, &RemoteMailboxId("h".into())).unwrap();
    assert_eq!(pending.len(), 2);

    store
        .queue_mailbox_change(account, &change("k", None), 4)
        .unwrap();
    assert!(!shares(store).contains_key("k"));
    // A sync replaces the shares with the server's.
    store
        .replace_mailboxes(account, &[mailbox("a", "Inbox", None), team])
        .unwrap();
    assert!(shares(store).is_empty());
}

/// A calendar the user creates (card ux-80): a placeholder row and its
/// queued create in one step, kept by a sync, then given its server id or
/// removed when the server refuses it.
pub fn new_collections_are_placeholders_until_the_server_confirms_them<S: Store + PimStore>(
    store: &S,
) {
    use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId};
    let account = account(store);
    let remote = |id: &str, name: &str| RemoteCollection {
        id: RemoteCollectionId(id.into()),
        name: name.into(),
        color: None,
        sort_order: 0,
        is_default: true,
        is_visible: true,
        may_write: true,
        may_delete: true,
        may_share: false,
        share_with: None,
    };
    store
        .replace_collections(account, PimKind::Calendar, &[remote("work", "Work")])
        .unwrap();
    let id = store
        .add_new_collection(
            account,
            PimKind::Calendar,
            "Calendar",
            Some("#7c3aed"),
            "k1",
            5,
        )
        .unwrap();
    let c = store.collection(id).unwrap().unwrap();
    assert!(c.is_new());
    assert_eq!(c.remote_id.0, "nomailer-new:k1");
    assert_eq!(
        (c.name.as_str(), c.effective_color()),
        ("Calendar", Some("#7c3aed"))
    );
    assert!(c.may_write && !c.is_default);
    let names: Vec<String> = store
        .collections(account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Work", "Calendar"]);
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(
        ops[0].kind,
        OperationKind::CreateCollection {
            collection: id,
            kind: PimKind::Calendar,
            name: "Calendar".into(),
            color: Some("#7c3aed".into()),
            key: "k1".into(),
        }
    );
    // A sync keeps the placeholder, also when the server has no calendar.
    store
        .replace_collections(account, PimKind::Calendar, &[])
        .unwrap();
    assert!(store.collection(id).unwrap().is_some());
    // Confirmed: the row takes the server id and is no longer new.
    let held = store
        .confirm_new_collection(id, &RemoteCollectionId("cal-k1".into()))
        .unwrap();
    assert_eq!(held, id);
    assert!(!store.collection(id).unwrap().unwrap().is_new());
    store.remove_new_collection(id).unwrap();
    assert!(
        store.collection(id).unwrap().is_some(),
        "a confirmed row stays"
    );
    store
        .replace_collections(account, PimKind::Calendar, &[remote("cal-k1", "Calendar")])
        .unwrap();
    assert_eq!(
        store.collections(account, PimKind::Calendar).unwrap().len(),
        1
    );

    // A sync stored the created collection before the create's answer came
    // back: the placeholder gives way to the synced row.
    let id2 = store
        .add_new_collection(account, PimKind::Contacts, "Contacts", None, "k2", 6)
        .unwrap();
    store
        .replace_collections(account, PimKind::Contacts, &[remote("book-k2", "Contacts")])
        .unwrap();
    assert_eq!(
        store.collections(account, PimKind::Contacts).unwrap().len(),
        2
    );
    let held = store
        .confirm_new_collection(id2, &RemoteCollectionId("book-k2".into()))
        .unwrap();
    assert_ne!(held, id2);
    assert!(store.collection(id2).unwrap().is_none());
    assert_eq!(
        store.collections(account, PimKind::Contacts).unwrap().len(),
        1
    );

    // Refused: the placeholder goes.
    let id3 = store
        .add_new_collection(account, PimKind::Calendar, "Other", None, "k3", 7)
        .unwrap();
    store.remove_new_collection(id3).unwrap();
    assert!(store.collection(id3).unwrap().is_none());
}

pub fn collection_shares_wait_until_the_server_confirms_them<S: Store + PimStore>(store: &S) {
    use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId};
    use nomailer_core::share::{self, SharePreset, ShareTarget};
    let account = account(store);
    let mut remote = RemoteCollection {
        may_share: true,
        share_with: Some(std::iter::once(("g".to_owned(), share::Rights::new())).collect()),
        id: RemoteCollectionId("cal".into()),
        name: "Team calendar".into(),
        color: None,
        sort_order: 0,
        is_default: true,
        is_visible: true,
        may_write: true,
        may_delete: true,
    };
    remote.share_with = Some(
        std::iter::once((
            "g".to_owned(),
            share::preset_rights(ShareTarget::Calendar, SharePreset::Reviewer),
        ))
        .collect(),
    );
    store
        .replace_collections(account, PimKind::Calendar, std::slice::from_ref(&remote))
        .unwrap();
    let id = store.collections(account, PimKind::Calendar).unwrap()[0].id;
    let editor = share::preset_rights(ShareTarget::Calendar, SharePreset::Editor);
    store
        .queue_collection_share(id, "h", Some(&editor), 1)
        .unwrap();
    store.queue_collection_share(id, "g", None, 2).unwrap();
    let c = store.collection(id).unwrap().unwrap();
    assert!(c.may_share);
    assert_eq!(c.pending_shares.len(), 2);
    let shown = c.effective_shares();
    assert_eq!(shown.keys().collect::<Vec<_>>(), vec!["h"]);
    // One operation sends every waiting change of the collection.
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].kind, OperationKind::SaveCollection(id));
    // A sync keeps the waiting changes on top of the server's list.
    store
        .replace_collections(account, PimKind::Calendar, std::slice::from_ref(&remote))
        .unwrap();
    assert_eq!(
        store.collection(id).unwrap().unwrap().pending_shares.len(),
        2
    );

    store
        .confirm_collection_share(id, "h", Some(&editor))
        .unwrap();
    // A confirmation of an older value keeps the newer change waiting.
    store
        .queue_collection_share(id, "g", Some(&editor), 3)
        .unwrap();
    store.confirm_collection_share(id, "g", None).unwrap();
    let c = store.collection(id).unwrap().unwrap();
    assert_eq!(c.pending_shares.keys().collect::<Vec<_>>(), vec!["g"]);
    assert_eq!(c.share_with.as_ref().unwrap().get("h"), Some(&editor));
    assert!(!c.share_with.as_ref().unwrap().contains_key("g"));
    store.discard_collection_shares(id).unwrap();
    assert!(
        store
            .collection(id)
            .unwrap()
            .unwrap()
            .pending_shares
            .is_empty()
    );
}

pub fn a_draft_keeps_the_address_it_is_sent_on_behalf_of<S: Store>(store: &S) {
    let account = account(store);
    let owner = EmailAddress {
        name: Some("Team Mailbox".into()),
        email: "team@example.test".into(),
    };
    let mut new = new_draft(account, "m1@example.test");
    new.content.on_behalf_of = Some(owner.clone());
    let draft = store.create_draft(&new).unwrap();
    assert_eq!(
        store.draft(draft).unwrap().unwrap().content.on_behalf_of,
        Some(owner)
    );
    let mut changed = content("Later");
    changed.on_behalf_of = None;
    store.save_draft(draft, &changed, 20).unwrap();
    assert_eq!(
        store.draft(draft).unwrap().unwrap().content.on_behalf_of,
        None
    );
}

pub fn a_linked_account_sends_through_its_parent<S: Store>(store: &S) {
    let parent = account(store);
    let added = store
        .replace_linked_accounts(
            parent,
            &[linked("c", "Team Mailbox", Some("team@example.test"))],
        )
        .unwrap();
    grant_submission(store, added[0], true);
    let (sender, behalf) = nomailer_core::queue::sending_account(store, added[0]).unwrap();
    assert_eq!(sender, parent);
    assert_eq!(
        behalf,
        Some(EmailAddress {
            name: Some("Team Mailbox".into()),
            email: "team@example.test".into(),
        })
    );
    assert_eq!(
        nomailer_core::queue::sending_account(store, parent).unwrap(),
        (parent, None)
    );
}

struct TestRandom;

impl nomailer_core::shell::Random for TestRandom {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(7);
    }
}

/// Card ux-127, D104: the report is an ordinary message, queued for
/// sending with the report attached; a refused one leaves no draft.
pub fn a_support_report_is_sent_through_the_queue<S: Store>(store: &S) {
    use nomailer_core::support::{self, Problem, ProblemKind, SupportReport};
    let account = account(store);
    store
        .replace_identities(account, &[identity("i1", "alice@example.test", "Alice")])
        .unwrap();
    let report = SupportReport {
        to: "support@example.test".into(),
        problem: Some(Problem {
            label: "Work can\u{2019}t sign in".into(),
            kind: ProblemKind::SignIn,
            account: Some(account),
        }),
        description: String::new(),
        app_line: support::app_line("0.1.30", "Windows", "x86_64"),
        report: Some(
            "Reported problem: account 1, sign-in refused\nNoMailer problem report\n".into(),
        ),
    };
    let draft =
        support::queue_report(store, &TestRandom, &TestClock, account, &report, 1 << 20).unwrap();
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(d.status, DraftStatus::Sending);
    assert_eq!(
        d.content.subject,
        "NoMailer problem report: Work can\u{2019}t sign in"
    );
    assert_eq!(d.content.to[0].email, "support@example.test");
    assert!(d.content.plain_text);
    assert!(d.content.identity.is_some());
    assert_eq!(
        nomailer_core::compose::plain_draft_text(&d.content.body_html, None).trim_end(),
        "(No description)\n\nProblem: Work can\u{2019}t sign in\nNoMailer 0.1.30 on Windows (x86_64)"
    );
    let files = store.draft_attachments(draft).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "nomailer-problem-report.txt");
    assert_eq!(files[0].content_type, "text/plain");
    assert_eq!(
        store.draft_attachment_data(files[0].id).unwrap().unwrap(),
        report.report.clone().unwrap().into_bytes()
    );
    assert!(kinds(store, account).contains(&"send".to_owned()));

    // Too large for the account: nothing is left behind to send.
    let before = store.operations(account).unwrap().len();
    assert!(support::queue_report(store, &TestRandom, &TestClock, account, &report, 10).is_err());
    assert!(
        store
            .operations(account)
            .unwrap()
            .iter()
            .skip(before)
            .all(|o| !matches!(o.kind, OperationKind::Send(_)))
    );
    // An address that is not one is refused before anything is made.
    let bad = SupportReport {
        to: "support".into(),
        ..report
    };
    assert!(support::queue_report(store, &TestRandom, &TestClock, account, &bad, 1 << 20).is_err());
}

pub fn read_only_folders_refuse_changes<S: Store>(store: &S) {
    use nomailer_core::share::{MailboxAccess, mailbox as right};
    let account = account(store);
    let mut team = mailbox("h", "Team", None);
    team.access = Some(MailboxAccess {
        rights: [right::READ_ITEMS.to_owned()].into_iter().collect(),
        share_with: None,
    });
    let mut open = mailbox("o", "Open", None);
    open.access = Some(MailboxAccess::full());
    store.replace_mailboxes(account, &[team, open]).unwrap();
    store
        .upsert_emails(account, &[email("e1", &["h"], Some(1), false)])
        .unwrap();
    let e1 = store.email_by_remote(account, &rid("e1")).unwrap().unwrap();
    let team = local(store, account, "h");
    let open = local(store, account, "o");
    assert!(nomailer_core::queue::set_keyword(store, &TestClock, e1, "$seen", true).is_err());
    assert!(nomailer_core::queue::move_email(store, &TestClock, e1, Some(team), open).is_err());
    assert!(nomailer_core::housekeeping::rename_mailbox(store, &TestClock, team, "New").is_err());
    assert!(nomailer_core::share::share_mailbox(store, &TestClock, team, "g", None).is_err());
    assert!(store.operations(account).unwrap().is_empty());
    // A folder with every right accepts them.
    assert!(
        nomailer_core::housekeeping::rename_mailbox(store, &TestClock, open, "Renamed").is_ok()
    );
}

/// Gives the linked account one shared folder, with or without `maySubmit`.
fn grant_submission<S: Store>(store: &S, linked: AccountId, submit: bool) {
    use nomailer_core::share::{SharePreset, ShareTarget, mailbox as right, preset_rights};
    let mut rights = preset_rights(ShareTarget::Mailbox, SharePreset::Editor);
    if submit {
        rights.insert(right::SUBMIT.to_owned());
    }
    let mut shared = mailbox("s", "Team", Some(MailboxRole::Inbox));
    shared.access = Some(nomailer_core::share::MailboxAccess {
        rights,
        share_with: None,
    });
    store.replace_mailboxes(linked, &[shared]).unwrap();
}

pub fn without_submission_rights_a_linked_account_sends_as_the_user<S: Store>(store: &S) {
    let parent = account(store);
    let added = store
        .replace_linked_accounts(parent, &[linked("c", "Team", Some("team@example.test"))])
        .unwrap();
    // Before a sync, and with an Editor share (no `maySubmit`): the user's own.
    assert_eq!(
        nomailer_core::queue::sending_account(store, added[0]).unwrap(),
        (parent, None)
    );
    grant_submission(store, added[0], false);
    assert_eq!(
        nomailer_core::queue::sending_account(store, added[0]).unwrap(),
        (parent, None)
    );
    assert!(!nomailer_core::share::may_send_on_behalf(store, added[0]).unwrap());
    grant_submission(store, added[0], true);
    assert!(nomailer_core::share::may_send_on_behalf(store, added[0]).unwrap());
}

pub fn on_behalf_of_is_accepted_only_for_a_linked_owner_who_allows_it<S: Store>(store: &S) {
    let parent = account(store);
    let added = store
        .replace_linked_accounts(
            parent,
            &[
                linked("c", "Team Mailbox", Some("team@example.test")),
                linked("d", "Dana", Some("dana@example.test")),
            ],
        )
        .unwrap();
    grant_submission(store, added[0], true);
    grant_submission(store, added[1], false);
    let draft = store
        .create_draft(&new_draft(parent, "m1@example.test"))
        .unwrap();
    let with = |email: &str, name: Option<&str>| DraftContent {
        on_behalf_of: Some(EmailAddress {
            name: name.map(str::to_owned),
            email: email.into(),
        }),
        ..content("Hello")
    };
    let invalid = |r: Result<(), nomailer_core::queue::QueueError>| {
        matches!(r, Err(nomailer_core::queue::QueueError::Invalid(_)))
    };
    // Two addresses smuggled into one, an unknown owner, an owner who does
    // not allow sending on their behalf.
    for bad in [
        "team@example.test>, <b@example.test",
        "someone@example.test",
        "dana@example.test",
    ] {
        assert!(
            invalid(nomailer_core::queue::save_draft(
                store,
                &TestClock,
                draft,
                with(bad, None)
            )),
            "{bad}"
        );
        assert!(
            invalid(nomailer_core::queue::send_draft(
                store,
                &TestClock,
                draft,
                with(bad, None)
            )),
            "{bad}"
        );
    }
    // The owner's stored address and name are kept, whatever the name sent.
    nomailer_core::queue::save_draft(
        store,
        &TestClock,
        draft,
        with("TEAM@example.test", Some("x\r\nBcc: y")),
    )
    .unwrap();
    assert_eq!(
        store.draft(draft).unwrap().unwrap().content.on_behalf_of,
        Some(EmailAddress {
            name: Some("Team Mailbox".into()),
            email: "team@example.test".into(),
        })
    );
}

pub fn folders_are_created_only_where_the_rights_allow<S: Store>(store: &S) {
    use nomailer_core::share::{MailboxAccess, mailbox as right};
    let parent = account(store);
    let added = store
        .replace_linked_accounts(parent, &[linked("c", "Team", Some("team@example.test"))])
        .unwrap();
    let mut reader = mailbox("r", "Reader", None);
    reader.access = Some(MailboxAccess {
        rights: [right::READ_ITEMS.to_owned()].into_iter().collect(),
        share_with: None,
    });
    let mut open = mailbox("o", "Open", None);
    open.access = Some(MailboxAccess::full());
    store.replace_mailboxes(added[0], &[reader, open]).unwrap();
    let r = local(store, added[0], "r");
    let o = local(store, added[0], "o");
    let create = |parent_folder| {
        nomailer_core::queue::create_mailbox(store, &TestClock, added[0], "New", parent_folder)
    };
    assert!(create(Some(r)).is_err(), "no mayCreateChild");
    assert!(
        create(None).is_err(),
        "no top-level folder in another user's account"
    );
    assert!(create(Some(o)).is_ok());
}

pub fn a_linked_account_goes_only_after_two_syncs_without_it<S: Store>(store: &S) {
    let parent = account(store);
    let added = store
        .replace_linked_accounts(parent, &[linked("c", "Team", None)])
        .unwrap();
    // One session that leaves it out keeps it, with its data and queue.
    store.replace_linked_accounts(parent, &[]).unwrap();
    assert!(store.account(added[0]).unwrap().is_some());
    // Listed again: the count starts over.
    store
        .replace_linked_accounts(parent, &[linked("c", "Team", None)])
        .unwrap();
    store.replace_linked_accounts(parent, &[]).unwrap();
    assert!(store.account(added[0]).unwrap().is_some());
    // Two in a row: gone.
    store.replace_linked_accounts(parent, &[]).unwrap();
    assert!(store.account(added[0]).unwrap().is_none());
}

/// Calendar and contacts changes the server refused (card ux-87).
pub fn refused_changes_are_kept_per_account_newest_first<S: Store + PimStore>(store: &S) {
    use nomailer_core::pim::refused::{
        RefusalReason, RefusedAction, RefusedChange, RefusedId, RefusedItem,
    };
    use nomailer_core::pim::{CollectionId, ObjectId};
    let a = account(store);
    let b = store
        .create_account(&NewAccount {
            name: "bob".into(),
            session_url: "https://mail.example.test/jmap/session".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    let answer = RefusedChange {
        id: RefusedId(0),
        account: a,
        at: 10,
        item: RefusedItem::Event,
        action: RefusedAction::Accept,
        object: Some(ObjectId(7)),
        collection: None,
        uid: Some("uid-review".into()),
        title: "Design review".into(),
        start: Some("2026-11-27T15:00:00".into()),
        organizer: Some("Lan Nguyen".into()),
        reason: RefusalReason::Permission,
    };
    let colour = RefusedChange {
        at: 20,
        item: RefusedItem::Calendar,
        action: RefusedAction::Colour,
        object: None,
        collection: Some(CollectionId(3)),
        uid: None,
        title: "Team".into(),
        start: None,
        organizer: None,
        reason: RefusalReason::Other,
        ..answer.clone()
    };
    let first = store.add_refused_change(&answer).unwrap();
    let second = store.add_refused_change(&colour).unwrap();
    let other = store
        .add_refused_change(&RefusedChange {
            account: b,
            ..answer.clone()
        })
        .unwrap();
    let listed = store.refused_changes(a).unwrap();
    assert_eq!(
        listed.iter().map(|r| r.id).collect::<Vec<_>>(),
        [second, first]
    );
    assert_eq!(
        listed[1],
        RefusedChange {
            id: first,
            ..answer.clone()
        }
    );
    assert_eq!(
        listed[0],
        RefusedChange {
            id: second,
            ..colour
        }
    );
    // Another account's record is neither listed nor removed.
    assert!(!store.remove_refused_change(a, other).unwrap());
    assert!(store.remove_refused_change(a, first).unwrap());
    assert!(!store.remove_refused_change(a, first).unwrap());
    assert_eq!(store.refused_changes(a).unwrap().len(), 1);
    // They go with their account.
    store.delete_account(b).unwrap();
    assert!(store.refused_changes(b).unwrap().is_empty());
    assert_eq!(store.refused_changes(a).unwrap().len(), 1);
}

/// Photos and event attachments in `pim_blobs` (card p4-22).
pub fn pim_blobs_are_kept_per_account<S: Store + PimStore>(store: &S) {
    use nomailer_core::pim::store::BlobPurpose;
    let a = account(store);
    let b = store
        .create_account(&NewAccount {
            name: "bob".into(),
            session_url: "https://mail.example.test/jmap/session".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    let local = store
        .add_pim_blob(a, BlobPurpose::Attachment, None, "text/plain", b"notes", 1)
        .unwrap();
    let got = store.pim_blob(local).unwrap().unwrap();
    assert_eq!(
        (got.account, got.blob_id.clone(), got.data.clone()),
        (a, None, b"notes".to_vec())
    );
    assert_eq!(got.purpose, BlobPurpose::Attachment);
    store.set_pim_blob_remote(local, "B-up").unwrap();
    assert_eq!(
        store.pim_blob_by_remote(a, "B-up").unwrap().unwrap().id,
        local
    );
    assert!(store.pim_blob_by_remote(b, "B-up").unwrap().is_none());

    store
        .add_pim_blob(a, BlobPurpose::Photo, Some("P1"), "image/png", b"one", 1)
        .unwrap();
    store
        .add_pim_blob(a, BlobPurpose::Photo, Some("P2"), "image/png", b"two", 1)
        .unwrap();
    // The same blob id replaces the row.
    store
        .add_pim_blob(a, BlobPurpose::Photo, Some("P1"), "image/jpeg", b"uno", 2)
        .unwrap();
    store
        .add_pim_blob(b, BlobPurpose::Photo, Some("P1"), "image/png", b"bob", 1)
        .unwrap();
    assert_eq!(
        store.pim_blob_remote_ids(a, BlobPurpose::Photo).unwrap(),
        ["P1", "P2"]
    );
    assert_eq!(
        store
            .pim_blob_remote_ids(a, BlobPurpose::Attachment)
            .unwrap(),
        ["B-up"]
    );
    let p1 = store.pim_blob_by_remote(a, "P1").unwrap().unwrap();
    assert_eq!(
        (p1.content_type.as_str(), p1.data.as_slice()),
        ("image/jpeg", b"uno".as_slice())
    );

    store
        .remove_pim_blobs(a, BlobPurpose::Photo, &["P1".into()])
        .unwrap();
    assert_eq!(
        store.pim_blob_remote_ids(a, BlobPurpose::Photo).unwrap(),
        ["P2"]
    );
    assert_eq!(
        store.pim_blob_remote_ids(b, BlobPurpose::Photo).unwrap(),
        ["P1"]
    );
    store.remove_pim_blob(local).unwrap();
    assert!(store.pim_blob(local).unwrap().is_none());

    store.delete_account(b).unwrap();
    assert!(
        store
            .pim_blob_remote_ids(b, BlobPurpose::Photo)
            .unwrap()
            .is_empty()
    );
}

// ---- changing an account's settings (card ux-41, D51) ----

pub fn connection_settings_change_in_place<S: Store>(store: &S) {
    let parent = account(store);
    let other = account(store);
    store
        .replace_mailboxes(parent, &[mailbox("a", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(parent, &[email("e1", &["a"], Some(1), true)])
        .unwrap();
    store.set_mail_state(parent, Some("s1")).unwrap();
    store.set_account_colour(parent, Some(5)).unwrap();
    let linked = store
        .replace_linked_accounts(parent, &[linked("c", "Team", None)])
        .unwrap();
    assert_eq!(store.server_fingerprint(parent).unwrap(), None);
    store
        .set_server_fingerprint(parent, Some("jmap1:abc"))
        .unwrap();
    assert_eq!(
        store.server_fingerprint(parent).unwrap().as_deref(),
        Some("jmap1:abc")
    );
    assert!(!store.pending_secret(parent).unwrap());

    store
        .change_connection(
            parent,
            "https://new.example.test/jmap",
            "bob@example.test",
            true,
        )
        .unwrap();
    let changed = store.account(parent).unwrap().unwrap();
    assert_eq!(changed.session_url, "https://new.example.test/jmap");
    assert_eq!(changed.username, "bob@example.test");
    // Everything else the account holds stays.
    assert_eq!(changed.mail_state.as_deref(), Some("s1"));
    assert_eq!(changed.colour, Some(5));
    assert_eq!(changed.id, parent);
    assert_eq!(
        store.server_fingerprint(parent).unwrap().as_deref(),
        Some("jmap1:abc")
    );
    assert_eq!(
        store.emails_by_remote(parent, &[rid("e1")]).unwrap().len(),
        1
    );
    assert!(store.pending_secret(parent).unwrap());
    // A linked account is reached through its parent's session.
    let team = store.account(linked[0]).unwrap().unwrap();
    assert_eq!(team.session_url, "https://new.example.test/jmap");
    assert_eq!(team.username, "bob@example.test");
    // Other accounts are untouched.
    let untouched = store.account(other).unwrap().unwrap();
    assert_eq!(untouched.username, "alice@example.test");
    assert!(!store.pending_secret(other).unwrap());

    store.clear_pending_secret(parent).unwrap();
    assert!(!store.pending_secret(parent).unwrap());
    store.set_server_fingerprint(parent, None).unwrap();
    assert_eq!(store.server_fingerprint(parent).unwrap(), None);
    // Unknown accounts are ignored.
    store
        .change_connection(AccountId(9999), "https://x.example.test", "x", true)
        .unwrap();
    store
        .set_server_fingerprint(AccountId(9999), Some("x"))
        .unwrap();
    assert!(!store.pending_secret(AccountId(9999)).unwrap());
    assert_eq!(store.server_fingerprint(AccountId(9999)).unwrap(), None);
}

pub fn email_samples_are_the_newest_of_a_mailbox<S: Store>(store: &S) {
    let account = with_mailboxes(store);
    let inbox = local(store, account, "a");
    let mut big = email("big", &["a"], Some(300), true);
    big.size = 4096;
    big.message_id = None;
    store
        .upsert_emails(
            account,
            &[
                email("old", &["a"], Some(100), true),
                big,
                email("mid", &["a"], Some(200), true),
                email("elsewhere", &["h"], Some(400), true),
            ],
        )
        .unwrap();
    let samples = store.email_samples(inbox, 2).unwrap();
    assert_eq!(
        samples,
        vec![
            nomailer_core::model::SampleEmail {
                id: rid("big"),
                message_id: None,
                size: 4096,
            },
            nomailer_core::model::SampleEmail {
                id: rid("mid"),
                message_id: Some("mid@example.test".into()),
                size: 100,
            },
        ]
    );
    assert_eq!(store.email_samples(inbox, 10).unwrap().len(), 3);
}

/// The new server as the same-mailbox check sees it.
struct Mirror {
    caps: MailCapabilities,
    fingerprint: Option<String>,
    emails: Vec<EmailSummary>,
    downloads: bool,
    asked: usize,
}

impl MailBackend for Mirror {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    fn downloads_mail(&self) -> bool {
        self.downloads
    }

    async fn fingerprint(&mut self) -> Result<Option<String>, MailError> {
        Ok(self.fingerprint.clone())
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(Vec::new())
    }

    async fn list_emails(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Err(MailError::Protocol("not listed by the check".into()))
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        self.asked += ids.len();
        Ok(self
            .emails
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::NotFound)
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Err(MailError::Protocol("not synced by the check".into()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        Err(MailError::Protocol("not synced by the check".into()))
    }
}

fn mirror(emails: Vec<EmailSummary>, fingerprint: Option<&str>) -> Mirror {
    Mirror {
        caps: MailCapabilities {
            mailboxes: true,
            email_in_several_mailboxes: true,
            sync_scope: SyncScopeKind::Account,
            change_tracking: ChangeTracking::Exact,
            custom_keywords: true,
            stable_mailbox_ids: true,
            server_preview: true,
            server_threads: true,
            server_search: true,
            list_by_date: true,
            list_ids: false,
        },
        fingerprint: fingerprint.map(str::to_owned),
        emails,
        downloads: false,
        asked: 0,
    }
}

pub fn same_mailbox_check_compares_fingerprint_and_sample<S: Store>(store: &S) {
    use nomailer_core::account_change::{Moved, SAMPLE_SIZE, Verdict, check, remember_fingerprint};
    let account = account(store);
    // Nothing stored: nothing to compare, and rebuilding costs nothing.
    let mut empty = mirror(Vec::new(), Some("jmap1:a"));
    assert_eq!(
        now(check(&mut empty, store, account)).unwrap(),
        Verdict::Moved(Moved::NothingStored)
    );
    // An empty account is decided by the fingerprint alone, once one is
    // stored.
    now(remember_fingerprint(&mut empty, store, account)).unwrap();
    assert_eq!(
        now(check(&mut empty, store, account)).unwrap(),
        Verdict::Same
    );
    let mut elsewhere = mirror(Vec::new(), Some("jmap1:z"));
    assert_eq!(
        now(check(&mut elsewhere, store, account)).unwrap(),
        Verdict::Moved(Moved::Fingerprint)
    );
    store.set_server_fingerprint(account, None).unwrap();
    let mut boxes = vec![
        mailbox("in", "Inbox", Some(MailboxRole::Inbox)),
        mailbox("sent", "Sent", Some(MailboxRole::Sent)),
        mailbox("big", "Archive", None),
        mailbox("small", "Notes", None),
    ];
    boxes[2].total_emails = Some(500);
    boxes[3].total_emails = Some(3);
    store.replace_mailboxes(account, &boxes).unwrap();
    let mut stored = Vec::new();
    for (folder, n) in [("in", 30), ("sent", 2), ("big", 30), ("small", 30)] {
        for i in 0..n {
            stored.push(email(
                &format!("{folder}{i}"),
                &[folder],
                Some(i64::from(i)),
                true,
            ));
        }
    }
    store.upsert_emails(account, &stored).unwrap();
    let samples = nomailer_core::account_change::sample(store, account, false).unwrap();
    assert!(samples.len() <= SAMPLE_SIZE);
    // The newest of the Inbox, of Sent and of the largest folder, never of
    // the small one.
    assert!(samples.iter().any(|s| s.id == rid("in29")));
    assert!(samples.iter().any(|s| s.id == rid("sent1")));
    assert!(samples.iter().any(|s| s.id == rid("big29")));
    assert!(!samples.iter().any(|s| s.id.0.starts_with("small")));
    assert!(!samples.iter().any(|s| s.id == rid("in0")));

    // The same server: every sampled id answers with its Message-ID and size.
    let mut same = mirror(stored.clone(), Some("jmap1:a"));
    now(remember_fingerprint(&mut same, store, account)).unwrap();
    assert_eq!(
        store.server_fingerprint(account).unwrap().as_deref(),
        Some("jmap1:a")
    );
    assert_eq!(
        now(check(&mut same, store, account)).unwrap(),
        Verdict::Same
    );
    assert_eq!(same.asked, samples.len());

    // Another fingerprint decides before any message is asked for.
    let mut other = mirror(stored.clone(), Some("jmap1:b"));
    assert_eq!(
        now(check(&mut other, store, account)).unwrap(),
        Verdict::Moved(Moved::Fingerprint)
    );
    assert_eq!(other.asked, 0);

    // A backend without a fingerprint is judged by the sample alone.
    let mut none = mirror(stored.clone(), None);
    assert_eq!(
        now(check(&mut none, store, account)).unwrap(),
        Verdict::Same
    );

    // With the same fingerprint, sampled messages missing on the server
    // were deleted there since the last sync: still the same mailbox.
    let some_gone: Vec<_> = stored
        .iter()
        .filter(|e| e.id != rid("sent1") && e.id != rid("in29"))
        .cloned()
        .collect();
    let mut deleted = mirror(some_gone.clone(), Some("jmap1:a"));
    assert_eq!(
        now(check(&mut deleted, store, account)).unwrap(),
        Verdict::Same
    );
    // But not when not one sampled id is found: a server that merely has
    // the same mailbox id (another server with `jmap1:a`) cannot be told
    // from a mailbox that was emptied, and a rebuild is the safe outcome.
    let mut all_gone = mirror(Vec::new(), Some("jmap1:a"));
    assert_eq!(
        now(check(&mut all_gone, store, account)).unwrap(),
        Verdict::Moved(Moved::Missing)
    );
    // Found with another Message-ID counts as different, not as found.
    let mut one_found = mirror(
        stored
            .iter()
            .filter(|e| e.id == rid("in29"))
            .cloned()
            .collect(),
        Some("jmap1:a"),
    );
    assert_eq!(
        now(check(&mut one_found, store, account)).unwrap(),
        Verdict::Same
    );
    // Without a fingerprint to compare, a missing message means moved.
    let mut missing = mirror(some_gone, None);
    assert_eq!(
        now(check(&mut missing, store, account)).unwrap(),
        Verdict::Moved(Moved::Missing)
    );

    // The same id naming another message, even with the same fingerprint.
    let mut changed = stored.clone();
    for e in &mut changed {
        if e.id == rid("in29") {
            e.message_id = Some("other@example.test".into());
        }
    }
    let mut different = mirror(changed, Some("jmap1:a"));
    assert_eq!(
        now(check(&mut different, store, account)).unwrap(),
        Verdict::Moved(Moved::Different)
    );
    let mut resized = stored.clone();
    for e in &mut resized {
        if e.id == rid("big29") {
            e.size += 1;
        }
    }
    let mut different = mirror(resized, Some("jmap1:a"));
    assert_eq!(
        now(check(&mut different, store, account)).unwrap(),
        Verdict::Moved(Moved::Different)
    );

    // A backend without a fingerprint keeps the stored one.
    now(remember_fingerprint(&mut none, store, account)).unwrap();
    assert_eq!(
        store.server_fingerprint(account).unwrap().as_deref(),
        Some("jmap1:a")
    );
}

pub fn same_mailbox_check_of_a_downloading_backend_samples_the_inbox<S: Store>(store: &S) {
    use nomailer_core::account_change::{Moved, Verdict, check};
    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("in", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("sent", "Sent", Some(MailboxRole::Sent)),
            ],
        )
        .unwrap();
    let inbox = vec![
        email("u1", &["in"], Some(1), true),
        email("u2", &["in"], Some(2), true),
    ];
    // Sent copies of a downloading backend exist on this computer only.
    let local_sent = email("local-sent", &["sent"], Some(3), true);
    let mut all = inbox.clone();
    all.push(local_sent);
    store.upsert_emails(account, &all).unwrap();
    let mut pop = mirror(inbox.clone(), None);
    pop.downloads = true;
    assert_eq!(now(check(&mut pop, store, account)).unwrap(), Verdict::Same);
    assert_eq!(pop.asked, 2);
    // The UIDLs are not on the new server.
    let mut elsewhere = mirror(vec![email("u9", &["in"], Some(9), true)], None);
    elsewhere.downloads = true;
    assert_eq!(
        now(check(&mut elsewhere, store, account)).unwrap(),
        Verdict::Moved(Moved::Missing)
    );
}

// ---- a moved mailbox and local mail (card ux-41, D51, slices 3 to 5) ----

fn calendar_named(id: &str, name: &str) -> nomailer_core::backend::pim::RemoteCollection {
    nomailer_core::backend::pim::RemoteCollection {
        may_share: false,
        share_with: None,
        id: nomailer_core::backend::pim::RemoteCollectionId(id.into()),
        name: name.into(),
        color: None,
        sort_order: 0,
        is_default: false,
        is_visible: true,
        may_write: true,
        may_delete: true,
    }
}

#[allow(clippy::too_many_lines)]
pub fn a_rebuild_keeps_exactly_what_stays<S: Store + PimStore>(store: &S) {
    use nomailer_core::account_change::{self, NOT_MADE};
    use nomailer_core::backend::pim::{PimKind, RemoteCollectionId, RemoteObjectId};
    use nomailer_core::pim::store::{NewObject, ServerWrite};
    use serde_json::json;

    let account = account(store);
    store.set_account_colour(account, Some(4)).unwrap();
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("in", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("work", "Work", None),
                mailbox("trash", "Deleted Items", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                email("e1", &["in"], Some(1), true),
                email("e2", &["work"], Some(2), true),
            ],
        )
        .unwrap();
    let e1 = store.email_by_remote(account, &rid("e1")).unwrap().unwrap();
    let e2 = store.email_by_remote(account, &rid("e2")).unwrap().unwrap();
    store.set_raw_body(e1, b"raw", 1).unwrap();
    store.set_mail_state(account, Some("s1")).unwrap();
    store
        .set_server_fingerprint(account, Some("imap1:1"))
        .unwrap();
    store
        .set_quota(
            account,
            QuotaStatus::Limited(QuotaUsage {
                used: 1,
                hard_limit: 10,
                soft_limit: None,
                warn_limit: None,
            }),
        )
        .unwrap();
    let linked = store
        .replace_linked_accounts(account, &[linked("c", "Team", None)])
        .unwrap();
    assert_eq!(linked.len(), 1);
    store
        .replace_identities(account, &[identity("i1", "Alice@example.test", "Old sig")])
        .unwrap();
    let old_identity = store.identities(account).unwrap()[0].id;
    store
        .set_reply_signature(old_identity, &ReplySignature::NoSignature)
        .unwrap();
    let draft = store
        .create_draft(&new_draft(account, "d1@example.test"))
        .unwrap();
    store
        .save_draft(
            draft,
            &DraftContent {
                identity: Some(old_identity),
                ..content("Draft")
            },
            11,
        )
        .unwrap();
    store
        .record_draft_saved(draft, &rid("old-copy"), &WriteCheckpoint("c1".into()))
        .unwrap();
    // Pending changes of each group.
    queue::set_keyword(store, &TestClock, e1, Keyword::FLAGGED, true).unwrap();
    queue::move_email(store, &TestClock, e2, None, local(store, account, "in")).unwrap();
    let folder = queue::create_mailbox(store, &TestClock, account, "Projects", None).unwrap();
    store
        .queue_rules(account, &rules_save("nomailer-rules", ""), 12)
        .unwrap();
    // Calendars: one event from the old server, one new and never sent.
    store
        .replace_collections(account, PimKind::Calendar, &[calendar_named("c1", "Team")])
        .unwrap();
    let team = store.collections(account, PimKind::Calendar).unwrap()[0].id;
    let body =
        json!({"@type": "Event", "uid": "u-old", "title": "Old", "start": "2026-01-01T10:00:00",
                      "timeZone": "Etc/UTC", "duration": "PT1H"})
        .as_object()
        .cloned()
        .unwrap();
    store
        .write_server_objects(
            account,
            PimKind::Calendar,
            &[ServerWrite {
                local: None,
                remote_id: RemoteObjectId("o1".into()),
                uid: "u-old".into(),
                index: nomailer_core::pim::index(PimKind::Calendar, &body),
                body: body.clone(),
                collections: vec![RemoteCollectionId("c1".into())],
            }],
        )
        .unwrap();
    let mut new_body = body.clone();
    new_body.insert("uid".into(), json!("u-new"));
    new_body.insert("title".into(), json!("New"));
    let new_event = store
        .create_object(
            &NewObject {
                account,
                kind: PimKind::Calendar,
                uid: "u-new".into(),
                index: nomailer_core::pim::index(PimKind::Calendar, &new_body),
                body: new_body,
                collections: vec![team],
                notify: true,
            },
            13,
        )
        .unwrap();

    // A template whose copy is on the old server.
    let mut filed = template_item(account, "t-1", "Weekly report");
    filed.remote_id = Some(rid("old-template"));
    let template = store.save_template_row(&filed).unwrap();

    let (plan, lines) = account_change::sort_queue(store, account, false, 20).unwrap();
    assert_eq!(plan.held.len(), 1);
    assert_eq!(plan.held[0].message_id, "e1@example.test");
    assert_eq!(plan.held[0].keyword, Keyword::FLAGGED);
    assert_eq!(lines.held, ["Flag 'Subject e1'"]);
    assert_eq!(lines.not_made, ["Move 'Subject e2' to Inbox"]);
    assert!(lines.kept.contains(&"Create folder 'Projects'".to_owned()));
    assert!(lines.kept.contains(&"Rules".to_owned()));
    assert!(lines.kept.contains(&"New event 'New'".to_owned()));
    assert_eq!(plan.kept_folders, std::slice::from_ref(&folder.remote_id));
    assert_eq!(plan.held_objects, [(new_event, true)]);
    account_change::rebuild(store, account, &plan).unwrap();

    // What stays.
    let after = store.account(account).unwrap().unwrap();
    assert_eq!(after.colour, Some(4));
    assert_eq!(after.mail_state, None);
    assert_eq!(store.server_fingerprint(account).unwrap(), None);
    assert_eq!(store.quota(account).unwrap(), QuotaStatus::Unsupported);
    assert!(
        store
            .accounts()
            .unwrap()
            .iter()
            .all(|a| a.parent != Some(account))
    );
    let folders = store.mailboxes(account).unwrap();
    assert_eq!(folders.len(), 1, "only the folder waiting to be created");
    assert_eq!(folders[0].remote_id, folder.remote_id);
    assert!(store.email(e1).unwrap().is_none());
    assert!(store.raw_body(e1).unwrap().is_none());
    assert!(store.identities(account).unwrap().is_empty());
    let kept_draft = store.draft(draft).unwrap().unwrap();
    assert_eq!(kept_draft.remote_id, None);
    assert_eq!(kept_draft.content.identity, None);
    let ops = store.operations(account).unwrap();
    let refused: Vec<_> = ops
        .iter()
        .filter(|o| o.state == OperationState::Failed)
        .collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].last_error.as_deref(), Some(NOT_MADE));
    assert!(matches!(refused[0].kind, OperationKind::ChangeEmail { .. }));
    assert!(
        !ops.iter()
            .any(|o| matches!(o.kind, OperationKind::SaveObject { .. }))
    );
    assert!(
        ops.iter()
            .any(|o| matches!(o.kind, OperationKind::CreateMailbox { .. }))
    );
    assert!(
        ops.iter()
            .any(|o| matches!(o.kind, OperationKind::SetRules { .. }))
    );
    assert!(
        queue::retry_change(store, &TestClock, account, refused[0].id).is_err(),
        "a change made for the old server is never made again"
    );
    assert!(
        store
            .collections(account, PimKind::Calendar)
            .unwrap()
            .is_empty()
    );
    assert!(store.object(new_event).unwrap().is_some());
    assert_eq!(store.held_changes(account).unwrap().len(), 1);
    // The template is kept and filed again on the new server.
    assert_eq!(store.template(template).unwrap().unwrap().remote_id, None);
    assert!(store.operations(account).unwrap().iter().any(|o| matches!(
        o.kind,
        OperationKind::SaveTemplate(t) if t == template
    )));

    // The new server's identities take the signature and the draft by
    // address, case aside; the different signature is saved there.
    store
        .replace_identities(account, &[identity("n1", "alice@example.test", "")])
        .unwrap();
    let identities = store.identities(account).unwrap();
    assert_eq!(identities[0].text_signature, "Old sig");
    assert_eq!(
        identities[0].reply_signature,
        Some(ReplySignature::NoSignature)
    );
    assert_eq!(
        store.draft(draft).unwrap().unwrap().content.identity,
        Some(identities[0].id)
    );
    assert!(kinds(store, account).contains(&"signature".to_owned()));

    // The new event goes into the calendar with the same name.
    store
        .replace_collections(
            account,
            PimKind::Calendar,
            &[calendar_named("x", "Personal"), calendar_named("y", "team")],
        )
        .unwrap();
    assert_eq!(
        store
            .rehome_held_objects(account, PimKind::Calendar, 30)
            .unwrap(),
        1
    );
    let placed = store.object(new_event).unwrap().unwrap();
    let y = store
        .collections(account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.remote_id.0 == "y")
        .unwrap();
    assert_eq!(placed.collections, [y.id]);
    assert!(store.operations(account).unwrap().iter().any(|o| matches!(
        o.kind,
        OperationKind::SaveObject { object, notify: true } if object == new_event
    )));
    assert_eq!(
        store
            .rehome_held_objects(account, PimKind::Calendar, 30)
            .unwrap(),
        0
    );
}

pub fn a_rebuild_keeps_downloaded_mail_as_local_folders<S: Store + PimStore>(store: &S) {
    use nomailer_core::account_change;
    use nomailer_core::model::{ON_COMPUTER_ROOT, on_computer};

    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("inbox", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("sent", "Sent", Some(MailboxRole::Sent)),
                mailbox("trash", "Trash", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    store
        .upsert_emails(
            account,
            &[
                email("u:1", &["inbox"], Some(1), false),
                email("sent-1", &["sent"], Some(2), true),
            ],
        )
        .unwrap();
    let u1 = store
        .email_by_remote(account, &rid("u:1"))
        .unwrap()
        .unwrap();
    store.set_raw_body(u1, b"downloaded", 1).unwrap();
    queue::set_keyword(store, &TestClock, u1, Keyword::FLAGGED, true).unwrap();
    store.set_mail_state(account, Some("seen")).unwrap();

    let (plan, lines) = account_change::sort_queue(store, account, true, 20).unwrap();
    assert!(plan.held.is_empty(), "made in the store already");
    assert!(lines.not_made.is_empty());
    account_change::rebuild(store, account, &plan).unwrap();

    let folders = store.mailboxes(account).unwrap();
    let root = folders
        .iter()
        .find(|m| m.remote_id.0 == ON_COMPUTER_ROOT)
        .unwrap();
    assert!(root.local);
    assert_eq!(folders.len(), 4);
    for f in folders.iter().filter(|m| m.id != root.id) {
        assert!(f.local && on_computer(&f.remote_id.0));
        assert_eq!(f.role, None);
        assert_eq!(f.parent.as_ref(), Some(&root.remote_id));
    }
    let trash = folders
        .iter()
        .find(|m| m.local_role == Some(MailboxRole::Trash))
        .unwrap();
    assert_eq!(trash.name, "Trash");
    let inbox = folders.iter().find(|m| m.name == "Inbox").unwrap();
    assert_eq!(inbox.total, Some(1));
    assert_eq!(inbox.unread, Some(1));
    let item = store.email(u1).unwrap().unwrap();
    assert!(item.keywords.contains(&Keyword::new(Keyword::FLAGGED)));
    assert_eq!(
        store.raw_body(u1).unwrap().as_deref(),
        Some(&b"downloaded"[..])
    );
    let local_id = store.email_locator(u1).unwrap().unwrap().remote_id;
    assert!(on_computer(&local_id.0));
    assert_eq!(store.local_mail_usage(account).unwrap().0, 2);
    assert!(
        store
            .operations(account)
            .unwrap()
            .iter()
            .all(|o| !matches!(o.kind, OperationKind::ChangeEmail { .. }))
    );

    // The new server's folders and mail come beside them.
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("n-in", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("n-trash", "Deleted Items", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    assert_eq!(store.mailboxes(account).unwrap().len(), 6);
    let mut copy = email("n1", &["n-in"], Some(1), true);
    copy.message_id = Some("u:1@example.test".into());
    store.upsert_emails(account, &[copy]).unwrap();
    assert_eq!(store.local_duplicates(account).unwrap(), [u1]);
    assert!(
        store
            .has_local_copy(account, "u:1@example.test", 100)
            .unwrap()
    );
    assert!(
        !store
            .has_local_copy(account, "u:1@example.test", 101)
            .unwrap()
    );
    assert_eq!(
        store
            .emails_by_message_id(account, "u:1@example.test")
            .unwrap()
            .len(),
        1,
        "local mail is not the server's"
    );
    // A reset of the server's mail and eviction leave local mail alone.
    store.clear_emails(account).unwrap();
    assert!(store.email(u1).unwrap().is_some());
    store
        .upsert_emails(account, &[email("n2", &["n-in"], Some(1), true)])
        .unwrap();
    let n2 = store.email_by_remote(account, &rid("n2")).unwrap().unwrap();
    store.set_raw_body(n2, b"server", 1).unwrap();
    assert_eq!(
        store.body_usage(account).unwrap(),
        6,
        "local mail is not cache"
    );
    let evicted = store
        .evict_bodies(
            account,
            &Eviction {
                target: 0,
                window_start: None,
                in_window_before: None,
                keep: &[],
            },
        )
        .unwrap();
    assert_eq!(evicted.count, 1);
    assert!(store.raw_body(n2).unwrap().is_none());
    assert!(store.raw_body(u1).unwrap().is_some());

    // Local mail stays local: no move to a server folder, delete goes to
    // the local Deleted Items and from there for good.
    let server_inbox = local(store, account, "n-in");
    assert!(queue::move_email(store, &TestClock, u1, None, server_inbox).is_err());
    queue::delete_email(store, &TestClock, u1).unwrap();
    assert_eq!(
        store.email_mailboxes(u1).unwrap(),
        std::slice::from_ref(&trash.remote_id)
    );
    queue::delete_email(store, &TestClock, u1).unwrap();
    assert!(store.email(u1).unwrap().is_none());
    let sent = store
        .email_by_remote(
            account,
            &RemoteEmailId(format!("computer:{}", {
                let ids = store
                    .remote_ids_in_mailbox(folders.iter().find(|m| m.name == "Sent").unwrap().id)
                    .unwrap();
                ids[0].0.trim_start_matches("computer:").to_owned()
            })),
        )
        .unwrap()
        .unwrap();
    assert_eq!(store.delete_local_emails(account, &[sent]).unwrap(), 1);
    assert_eq!(store.local_mail_usage(account).unwrap().0, 0);
}

pub fn held_changes_wait_for_their_message_and_drop_when_folders_are_complete<S: Store>(store: &S) {
    use nomailer_core::account_change::{self, HeldChange, RebuildPlan};
    let account = account(store);
    let held = |id: &str, set: bool| HeldChange {
        id: 0,
        message_id: format!("{id}@example.test"),
        keyword: Keyword::SEEN.into(),
        set,
        held_at: 5,
        dropped: false,
    };
    account_change::rebuild(
        store,
        account,
        &RebuildPlan {
            now: 5,
            held: vec![held("a", true), held("gone", true)],
            ..RebuildPlan::default()
        },
    )
    .unwrap();
    // Nothing synced yet: both wait.
    let report = account_change::apply_held_changes(store, &TestClock, account).unwrap();
    assert_eq!((report.applied, report.dropped, report.waiting), (0, 0, 2));
    store
        .replace_mailboxes(account, &[mailbox("in", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(account, &[email("a", &["in"], Some(1), false)])
        .unwrap();
    store.set_mail_state(account, Some("s")).unwrap();
    let report = account_change::apply_held_changes(store, &TestClock, account).unwrap();
    assert_eq!((report.applied, report.dropped, report.waiting), (1, 0, 1));
    let a = store.email_by_remote(account, &rid("a")).unwrap().unwrap();
    assert!(!store.email(a).unwrap().unwrap().is_unread());
    assert!(
        store
            .operations(account)
            .unwrap()
            .iter()
            .any(|o| matches!(o.kind, OperationKind::ChangeEmail { .. }))
    );
    // Every folder complete: the other one is dropped, and kept to show.
    store
        .set_mailbox_backfill(local(store, account, "in"), None, true)
        .unwrap();
    let report = account_change::apply_held_changes(store, &TestClock, account).unwrap();
    assert_eq!((report.applied, report.dropped, report.waiting), (0, 1, 0));
    let left = store.held_changes(account).unwrap();
    assert_eq!(left.len(), 1);
    assert!(left[0].dropped);
    store.remove_held_changes(&[left[0].id]).unwrap();
    assert!(store.held_changes(account).unwrap().is_empty());
}

pub fn restarted_downloads_keep_the_mail_as_local<S: Store>(store: &S) {
    use nomailer_core::account_change::NewConnection;
    use nomailer_core::model::on_computer;
    let account = account(store);
    store
        .replace_mailboxes(
            account,
            &[
                mailbox("inbox", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("trash", "Trash", Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    store
        .upsert_emails(account, &[email("u:1", &["inbox"], Some(1), true)])
        .unwrap();
    let id = store
        .email_by_remote(account, &rid("u:1"))
        .unwrap()
        .unwrap();
    // A delete waiting for the old POP3 server, by its UIDL.
    queue::set_keyword(store, &TestClock, id, Keyword::FLAGGED, true).unwrap();
    store.set_mail_state(account, Some("old")).unwrap();
    store.set_server_fingerprint(account, Some("f")).unwrap();
    store
        .restart_downloads(
            account,
            Some("new"),
            Some(&NewConnection {
                session_url: "pop3://new.example.test".into(),
                username: "bob@example.test".into(),
                pending_secret: true,
            }),
        )
        .unwrap();
    let remote = store.email_locator(id).unwrap().unwrap().remote_id;
    assert!(on_computer(&remote.0));
    let folders = store.mailboxes(account).unwrap();
    assert!(folders.iter().all(|m| m.local), "the old folders are local");
    let inbox = folders.iter().find(|m| m.name == "Inbox").unwrap();
    assert_eq!(
        store.email_mailboxes(id).unwrap(),
        std::slice::from_ref(&inbox.remote_id)
    );
    assert!(
        store.operations(account).unwrap().is_empty(),
        "changes for the old server are dropped"
    );
    let after = store.account(account).unwrap().unwrap();
    assert_eq!(after.mail_state.as_deref(), Some("new"));
    assert_eq!(after.username, "bob@example.test");
    assert!(store.pending_secret(account).unwrap());
    assert!(
        store
            .has_local_copy(account, "u:1@example.test", 100)
            .unwrap()
    );
    // A delete now goes to the local Deleted Items, then for good.
    queue::delete_email(store, &TestClock, id).unwrap();
    let trash = folders
        .iter()
        .find(|m| m.local_role == Some(MailboxRole::Trash))
        .unwrap();
    assert_eq!(
        store.email_mailboxes(id).unwrap(),
        std::slice::from_ref(&trash.remote_id)
    );
}

pub fn earlier_refused_changes_are_never_retried_after_a_rebuild<S: Store + PimStore>(store: &S) {
    use nomailer_core::account_change::{self, NOT_MADE};
    let account = account(store);
    store
        .replace_mailboxes(account, &[mailbox("in", "Inbox", Some(MailboxRole::Inbox))])
        .unwrap();
    store
        .upsert_emails(account, &[email("e1", &["in"], Some(1), true)])
        .unwrap();
    let e1 = store.email_by_remote(account, &rid("e1")).unwrap().unwrap();
    queue::set_keyword(store, &TestClock, e1, Keyword::FLAGGED, true).unwrap();
    let op = store.operations(account).unwrap()[0].id;
    store
        .fail_operation(op, "The server refused the change.")
        .unwrap();
    let (plan, _) = account_change::sort_queue(store, account, false, 20).unwrap();
    account_change::rebuild(store, account, &plan).unwrap();
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].last_error.as_deref(), Some(NOT_MADE));
    assert!(queue::retry_change(store, &TestClock, account, op).is_err());
}

/// Pages listed at once with their summaries (card perf-08): never more
/// pages than asked for, a page that failed stops its folder there (the
/// pages after it are dropped and the cursor stays at the page before it),
/// the next step continues from that cursor without a message lost or
/// stored twice, and a folder whose first page failed keeps its place.
pub fn backfill_pages_with_summaries_stop_at_a_failed_page<S: Store>(store: &S) {
    let emails: Vec<EmailSummary> = (0..7)
        .map(|i| email(&format!("in{i}"), &["a"], Some(100 + i), false))
        .collect();
    let mut backend = Paged::new(emails, 1);
    backend.at_once = true;
    let account = backfill_account(store, &backend);
    let [inbox] = mailbox_ids(store, account, &["a"])[..] else {
        unreachable!()
    };
    let place = |store: &S| store.mailbox(inbox).unwrap().unwrap().backfill_cursor;

    // The third page fails: two pages are stored, the cursor is after them.
    backend.fail_page = Some(("a".into(), 2));
    let step = now(backfill_pages(
        &mut backend,
        store,
        account,
        None,
        4,
        4,
        true,
    ))
    .unwrap();
    let PagesStep::More {
        mailboxes, stored, ..
    } = step
    else {
        panic!("{step:?}")
    };
    assert_eq!(mailboxes, [(inbox, false)]);
    assert_eq!(stored, 2);
    assert_eq!(place(store).as_deref(), Some("at:2"));
    assert!(backend.asked.iter().all(|(_, pages)| *pages <= 4));

    // The first page fails: the step fails and nothing moves.
    backend.fail_page = Some(("a".into(), backend.pages_listed));
    assert!(
        now(backfill_pages(
            &mut backend,
            store,
            account,
            None,
            4,
            1,
            true
        ))
        .is_err()
    );
    assert_eq!(place(store).as_deref(), Some("at:2"));
    assert_eq!(store.mailbox_stored_counts(account).unwrap(), [(inbox, 2)]);

    // The failure is over: the rest follows, each message stored once.
    backend.fail_page = None;
    let step = now(backfill_pages(
        &mut backend,
        store,
        account,
        None,
        4,
        6,
        true,
    ))
    .unwrap();
    let PagesStep::More {
        mailboxes, stored, ..
    } = step
    else {
        panic!("{step:?}")
    };
    assert_eq!(mailboxes, [(inbox, true)]);
    assert_eq!(stored, 5);
    assert_eq!(store.mailbox_stored_counts(account).unwrap(), [(inbox, 7)]);
    assert!(store.mailbox(inbox).unwrap().unwrap().backfill_done);
}
