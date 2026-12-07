//! Rules on an IMAP account through ManageSieve (card p5-08, D71) against
//! the IMAP test mailbox, through the shell's real connections, the core's
//! rules sync and queue, and an in-memory SQLite store. Ignored by default;
//! the variables are those of `dev_server_imap`, and none is printed.
//!
//! It probes the ManageSieve server on the IMAP host (port 4190, STARTTLS),
//! records the scripts there and which one is active, creates a tagged
//! nested folder, then puts a tagged synthetic script in Roundcube's format
//! as the active script (D72): one rule nomailer can edit (filing the tagged
//! subject into the folder, marked read) and one it cannot. It loads the
//! rules, checks that the first is editable and the second read-only, adds
//! a flag and stop to the first, saves, and checks that the tagged script is
//! still the active one, that no `nomailer-rules` was written and that the
//! second rule is byte-identical. A tagged message sent to the test address
//! itself must be filed by the edited rule, marked read and flagged.
//! Afterwards the script that was active before is active again (or none),
//! the tagged script, folders and messages are deleted, also after a failed
//! step. Prints booleans and counts only, never script text.

use std::time::Duration;

use nomailer_backend_imap::{ImapAccount, managesieve};
use nomailer_core::backend::mail::{
    EmailAddress, Keyword, MailBackend, MailChanges, MailboxChange, MailboxRole, PageRequest,
    RemoteMailboxId,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::backend::submit::{Earlier, Folders, MailSubmission, OutgoingMessage};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::NewAccount;
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit, Script};
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;

use crate::backend::ImapBackend;
use crate::connector::TcpConnector;
use crate::dev_server_imap_test::settings;
use crate::platform::{OsRandom, SystemClock};

async fn connect() -> ImapBackend {
    ImapAccount::connect(TcpConnector, settings(), OsRandom, SystemClock)
        .await
        .unwrap()
}

/// A ManageSieve session of its own, for setting up and restoring.
async fn sieve()
-> managesieve::Client<<TcpConnector as nomailer_backend_imap::StreamConnector>::Stream> {
    let s = settings();
    managesieve::connect(
        &TcpConnector,
        &s.address.imap.host,
        &s.user,
        s.credential.password().unwrap_or_default(),
    )
    .await
    .unwrap()
}

/// What the test created, for the cleanup.
#[derive(Default)]
struct Created {
    script: Option<String>,
    parent: Option<RemoteMailboxId>,
    child: Option<RemoteMailboxId>,
    subject: Option<String>,
}

#[test]
#[ignore = "needs an IMAP and SMTP test server with ManageSieve"]
fn dev_server_imap_sieve() {
    tauri::async_runtime::block_on(async {
        let mut client = sieve().await;
        let before = client.list_scripts().await.unwrap();
        let was_active = before.iter().find(|s| s.active).map(|s| s.name.clone());
        println!(
            "before: scripts={} active={}",
            before.len(),
            was_active.is_some()
        );
        assert!(
            !before.iter().any(|s| s.name == queue::RULES_SCRIPT),
            "the mailbox already has a script named nomailer-rules; remove it first"
        );
        let mut created = Created::default();
        let result = run(&mut created).await;
        cleanup(&mut client, was_active.as_deref(), &created).await;
        let after = client.list_scripts().await.unwrap();
        println!(
            "restored: scripts={} same_active={}",
            after.len(),
            after.iter().find(|s| s.active).map(|s| s.name.clone()) == was_active
        );
        client.logout().await;
        assert!(after == before, "the scripts are as they were");
        result.unwrap();
    });
}

async fn run(created: &mut Created) -> Result<(), String> {
    let mut backend = connect().await;
    let probe = backend
        .probe_sieve()
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    println!(
        "probe: offered={} rules={} extensions={} mime={}",
        probe.offered,
        probe.supports_rules(),
        probe.extensions.len(),
        probe.extensions.iter().any(|e| e == "mime")
    );
    if !probe.supports_rules() {
        return Err("the server does not offer rules".into());
    }
    let separator = backend.sieve_folder_separator();
    println!(
        "separator: known={} dot={}",
        separator.is_some(),
        separator.as_deref() == Some(".")
    );

    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "dev".into(),
            session_url: settings().address.to_url(),
            username: settings().user,
        })
        .unwrap();
    sync_account(&mut backend, &store, account)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;

    // Stores the hierarchy delimiter, which rule paths use.
    queue::sync_rules(&mut backend, &store, &SystemClock, account)
        .await
        .map_err(|_| "the rules sync failed".to_owned())?;
    let tag = new_message_id(&OsRandom, "x@example.test")[..8].to_owned();
    // A nested tagged folder: its rule path must be its full mailbox name.
    let parent = backend
        .create_folder(&format!("nomailer-sieve-{tag}"), None)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    created.parent = Some(parent.id.clone());
    // A LIST teaches the backend the new parent's delimiter.
    sync_account(&mut backend, &store, account)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let child = backend
        .create_folder("filed", Some(&parent.id))
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    created.child = Some(child.id.clone());
    sync_account(&mut backend, &store, account)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let paths = queue::rule_folders(&store, account).unwrap();
    let stored_child = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .position(|m| m.remote_id == child.id)
        .ok_or("the new folder was not synced")?;
    let path = paths[stored_child].path.clone();
    let full_name = nomailer_backend_imap::utf7::decode(&child.id.0);
    println!("folder: path_is_full_name={}", path == full_name);
    if path != full_name {
        return Err("the rule path is not the full mailbox name".into());
    }

    // A tagged script as Roundcube writes it, made active.
    let name = format!("nomailer-test-webmail-{tag}");
    let opaque = format!(
        "# rule:[webmail only {tag}]\r\n\
         if anyof (header :matches \"subject\" \"*{tag}-never*\", header :contains \"x-nomailer-test\" \"{tag}\")\r\n\
         {{\r\n\tkeep;\r\n}}\r\n"
    );
    let text = format!(
        "require [\"fileinto\",\"imap4flags\"];\r\n\
         # rule:[nomailer test {tag}]\r\n\
         if header :contains \"subject\" \"[sieve-{tag}]\"\r\n\
         {{\r\n\taddflag \"\\\\Seen\";\r\n\tfileinto {};\r\n}}\r\n{opaque}",
        nomailer_core::rules::sieve::quote(&path)
    );
    {
        let mut client = sieve().await;
        client
            .put_script(&name, &text)
            .await
            .map_err(|e| format!("{:?}", e.kind()))?;
        created.script = Some(name.clone());
        client
            .set_active(&name)
            .await
            .map_err(|e| format!("{:?}", e.kind()))?;
        client.logout().await;
    }
    queue::sync_rules(&mut backend, &store, &SystemClock, account)
        .await
        .map_err(|_| "the save was refused".to_owned())?;
    let view = queue::rules(&store, account).map_err(|e| e.to_string())?;
    let shown = view.script.as_deref() == Some(name.as_str());
    let kinds: Vec<bool> = view.rows.iter().map(|r| r.rule.is_some()).collect();
    println!(
        "sync: supported={} shown={shown} rows={} editable={kinds:?}",
        view.supported,
        view.rows.len()
    );
    if !(view.supported && shown && kinds == [true, false]) {
        return Err("the webmail script was not read as expected".into());
    }
    let mut edited = view.rows[0].rule.clone().ok_or("no rule")?;
    edited.flag = true;
    edited.stop = true;
    let edit = RulesEdit {
        rows: vec![
            Row::Rule {
                block: Some(view.rows[0].block),
                rule: edited.clone(),
            },
            Row::Keep {
                block: view.rows[1].block,
                enabled: true,
            },
        ],
        blocked: None,
    };
    let saved = queue::save_rules(
        &store,
        &SystemClock,
        account,
        &view.base,
        view.expected.as_deref(),
        &edit,
        false,
    )
    .map_err(|_| "the rules sync failed".to_owned())?;
    let report = queue::run_due(&mut backend, &store, &SystemClock, account)
        .await
        .unwrap();
    println!(
        "save: queued={} done={} failed={}",
        saved == queue::SaveOutcome::Queued,
        report.done,
        report.failed
    );
    if report.done != 1 {
        return Err("the rules were not saved".into());
    }
    let scripts = backend
        .sieve_scripts()
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let still_active = scripts.iter().any(|s| s.name == name && s.active);
    let no_ours = !scripts.iter().any(|s| s.name == queue::RULES_SCRIPT);
    let server = backend
        .sieve_content(&name)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let opaque_kept = server.ends_with(&opaque);
    let rule_back = Script::parse(&server)
        .ok()
        .and_then(|s| s.rules().next().and_then(|(_, r)| r.rule.clone()));
    let read_back = rule_back.as_ref() == Some(&edited);
    println!(
        "server: still_active={still_active} no_nomailer_rules={no_ours} opaque_byte_identical={opaque_kept} edit_read_back={read_back}"
    );
    if !(still_active && no_ours && opaque_kept && read_back) {
        return Err("the scripts on the server are not as expected".into());
    }

    // Delivery: a tagged message to the test address itself.
    let address = settings().address.address;
    let subject = format!("nomailer sieve test [sieve-{tag}]");
    created.subject = Some(subject.clone());
    let message = OutgoingMessage {
        importance: Default::default(),
        sensitivity: Default::default(),
        sender: None,
        message_id: new_message_id(&OsRandom, &address),
        identity: None,
        from: EmailAddress {
            name: Some("nomailer test".into()),
            email: address.clone(),
        },
        to: vec![EmailAddress {
            name: None,
            email: address.clone(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.clone(),
        html: "<p>Synthetic test message.</p>".into(),
        text: "Synthetic test message.".into(),
        in_reply_to: Vec::new(),
        references: Vec::new(),
        attachments: Vec::new(),
        read_receipt_to: None,
        delivery_receipt: false,
    };
    let mailboxes = backend
        .list_mailboxes()
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let with_role = |r: MailboxRole| {
        mailboxes
            .iter()
            .find(|m| m.role == Some(r))
            .map(|m| m.id.clone())
    };
    let folders = Folders {
        drafts: with_role(MailboxRole::Drafts).ok_or("no Drafts folder")?,
        sent: with_role(MailboxRole::Sent),
    };
    let none = Earlier {
        known: None,
        unconfirmed_since: None,
    };
    backend
        .send(&message, &folders, none)
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let mut filed = None;
    for _ in 0..30 {
        let page = backend
            .list_emails(
                &child.id,
                &PageRequest {
                    limit: 20,
                    after: None,
                },
            )
            .await
            .map_err(|e| format!("{:?}", e.kind()))?;
        filed = page
            .emails
            .into_iter()
            .find(|e| e.subject.as_deref() == Some(subject.as_str()));
        if filed.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let inbox = with_role(MailboxRole::Inbox).ok_or("no Inbox")?;
    let inbox_page = backend
        .list_emails(
            &inbox,
            &PageRequest {
                limit: 50,
                after: None,
            },
        )
        .await
        .map_err(|e| format!("{:?}", e.kind()))?;
    let in_inbox = inbox_page
        .emails
        .into_iter()
        .any(|e| e.subject.as_deref() == Some(subject.as_str()));
    let filed_ok = filed.as_ref().is_some_and(|e| {
        e.keywords.contains(&Keyword::new(Keyword::SEEN))
            && e.keywords.contains(&Keyword::new(Keyword::FLAGGED))
    });
    println!(
        "delivery: filed={} read_and_flagged={} left_in_inbox={}",
        filed.is_some(),
        filed_ok,
        in_inbox
    );
    if !(filed_ok && !in_inbox) {
        return Err("the rule did not file the message".into());
    }
    backend.logout().await;
    Ok(())
}

/// Restores the active script, deletes the tagged scripts, the folders
/// (with the filed message) and the copy in Sent. Every step is tried.
async fn cleanup(
    client: &mut managesieve::Client<
        <TcpConnector as nomailer_backend_imap::StreamConnector>::Stream,
    >,
    was_active: Option<&str>,
    created: &Created,
) {
    let restored = client.set_active(was_active.unwrap_or("")).await.is_ok();
    let mut deleted = 0;
    for name in [Some(queue::RULES_SCRIPT), created.script.as_deref()]
        .into_iter()
        .flatten()
    {
        match client.delete_script(name).await {
            Ok(()) => deleted += 1,
            Err(nomailer_core::backend::mail::MailError::NotFound) => {}
            Err(e) => println!("cleanup: script delete failed: {:?}", e.kind()),
        }
    }
    let mut backend = connect().await;
    let mut folders = Vec::new();
    folders.extend(created.child.clone());
    folders.extend(created.parent.clone());
    let folders_gone = folders.is_empty()
        || backend
            .change_folder(&MailboxChange::Destroy {
                mailboxes: folders,
                emails: Vec::new(),
            })
            .await
            .is_ok();
    // The copy in Sent and anything that was not filed.
    let mut messages = 0;
    if let Some(subject) = &created.subject
        && let Ok(mailboxes) = backend.list_mailboxes().await
    {
        for m in mailboxes
            .iter()
            .filter(|m| matches!(m.role, Some(MailboxRole::Sent | MailboxRole::Inbox)))
        {
            let Ok(page) = backend
                .list_emails(
                    &m.id,
                    &PageRequest {
                        limit: 50,
                        after: None,
                    },
                )
                .await
            else {
                continue;
            };
            for e in page
                .emails
                .into_iter()
                .filter(|e| e.subject.as_deref() == Some(subject.as_str()))
            {
                if backend
                    .change_email(&e.id, &nomailer_core::backend::mail::EmailChange::Destroy)
                    .await
                    .is_ok()
                {
                    messages += 1;
                }
            }
        }
    }
    println!(
        "cleanup: active_restored={restored} scripts_deleted={deleted} folders_deleted={folders_gone} messages_deleted={messages}"
    );
    backend.logout().await;
}
