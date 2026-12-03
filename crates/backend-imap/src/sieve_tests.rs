//! Rules on an IMAP account through ManageSieve (card p5-08, D71): the
//! probe, the folder separator and the core's rules sync and queue against
//! scripted IMAP and ManageSieve sessions and the in-memory store.

use std::time::Duration;

use nomailer_core::backend::mail::{MailError, MailboxRole, RemoteMailbox, RemoteMailboxId};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::model::{AccountId, NewAccount, RulesScript};
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit, Script};
use nomailer_core::rules::{Condition, Disposition, Field, Rule, RuleSet};
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_store_mem::MemStore;

use crate::managesieve::mock::SieveMock;
use crate::mock::MockStream;
use crate::test_connector::TestConnector;
use crate::{AccountAddress, ImapAccount, ImapSettings, SieveProbe};

/// An IMAP session that lists folders with `.` as the hierarchy delimiter.
const IMAP: &str = "S: * OK Test server ready
C: LOGIN \"user@example.test\" \"test-password\"
S: {tag} OK Logged in
C: CAPABILITY
S: * CAPABILITY IMAP4rev1 SPECIAL-USE
S: {tag} OK CAPABILITY completed
C: LIST \"\" \"*\" RETURN (SPECIAL-USE)
S: * LIST (\\HasChildren) \".\" \"INBOX\"
S: * LIST (\\HasNoChildren \\Junk) \".\" \"INBOX.Junk\"
S: * LIST (\\HasNoChildren) \".\" \"INBOX.Projects\"
S: {tag} OK LIST completed
C: STATUS \"INBOX\" (MESSAGES UNSEEN)
S: * STATUS \"INBOX\" (MESSAGES 0 UNSEEN 0)
S: {tag} OK STATUS completed
C: STATUS \"INBOX.Junk\" (MESSAGES UNSEEN)
S: * STATUS \"INBOX.Junk\" (MESSAGES 0 UNSEEN 0)
S: {tag} OK STATUS completed
C: STATUS \"INBOX.Projects\" (MESSAGES UNSEEN)
S: * STATUS \"INBOX.Projects\" (MESSAGES 0 UNSEEN 0)
S: {tag} OK STATUS completed
";

/// A ManageSieve session up to the sign-in, with the given extensions.
fn sieve_login(extensions: &str) -> String {
    format!(
        "S: \"IMPLEMENTATION\" \"Example ManageSieve\"
S: \"SIEVE\" \"{extensions}\"
S: \"SASL\" \"\"
S: \"STARTTLS\"
S: \"VERSION\" \"1.0\"
S: OK
C: STARTTLS
S: OK
T: tls
S: \"IMPLEMENTATION\" \"Example ManageSieve\"
S: \"SIEVE\" \"{extensions}\"
S: \"SASL\" \"PLAIN\"
S: \"VERSION\" \"1.0\"
S: OK
C: AUTHENTICATE \"PLAIN\" \"AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ=\"
S: OK
"
    )
}

const EXTENSIONS: &str = "fileinto imap4flags mime vacation";

/// A foreign script, active, as Roundcube's managesieve plugin might write.
const FOREIGN: &str = "require [\"fileinto\"];\r\nif header :contains \"subject\" \"report\" { fileinto \"INBOX.Reports\"; }\r\n";

fn foreign_listed() -> String {
    let mut t =
        "C: LISTSCRIPTS\nS: \"roundcube\" ACTIVE\nS: OK\nC: GETSCRIPT \"roundcube\"\nS: {#}\n"
            .to_owned();
    for line in FOREIGN.split_terminator("\r\n") {
        t.push_str(&format!("L: {line}\n"));
    }
    t.push_str("S:\nS: OK\n");
    t
}

struct Fixed;
impl Random for Fixed {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(7);
    }
}
impl Clock for Fixed {
    fn now_unix_millis(&self) -> i64 {
        1_795_338_300_000
    }
    async fn sleep(&self, _: Duration) {}
}

fn settings() -> ImapSettings {
    ImapSettings {
        address: AccountAddress::parse(
            "imaps://imap.example.test/?smtp=submissions://smtp.example.test&address=user%40example.test",
        )
        .unwrap(),
        user: "user@example.test".into(),
        credential: crate::Credential::Password("test-password".into()),
        name: None,
    }
}

async fn imap_account(sieve: &str) -> (ImapAccount<TestConnector, Fixed, Fixed>, SieveMock) {
    let mock = SieveMock::from_transcript(sieve);
    let connector = TestConnector {
        imap: Some(MockStream::from_transcript(IMAP)),
        smtp: None,
        sieve: Some(mock.clone()),
    };
    let account = ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap();
    (account, mock)
}

fn store() -> (MemStore, AccountId) {
    let store = MemStore::new();
    let account = store
        .create_account(&NewAccount {
            name: "user@example.test".into(),
            session_url: "imaps://imap.example.test".into(),
            username: "user@example.test".into(),
        })
        .unwrap();
    (store, account)
}

fn rule_set() -> RuleSet {
    RuleSet {
        rules: vec![Rule {
            name: "Reports".into(),
            enabled: true,
            conditions: vec![Condition::Contains {
                field: Field::Subject,
                text: "[rule-test]".into(),
            }],
            mark_read: true,
            flag: false,
            disposition: Disposition::MoveTo("INBOX.Projects".into()),
            stop: true,
        }],
        ..RuleSet::default()
    }
}

#[tokio::test]
async fn the_probe_offers_rules_and_names_folders_with_the_delimiter() {
    let (mut account, mock) = imap_account(&sieve_login(EXTENSIONS)).await;
    // Before a probe or a value from the shell, rules are not offered.
    assert!(!account.sieve_supported());
    let probe = account.probe_sieve().await.unwrap();
    assert!(probe.offered && probe.supports_rules());
    assert!(account.sieve_supported());
    assert_eq!(
        account.sieve_extensions(),
        vec!["fileinto", "imap4flags", "mime", "vacation"]
    );
    assert_eq!(account.sieve_folder_separator().as_deref(), Some("."));
    assert_eq!(mock.remaining(), 0);
}

#[tokio::test]
async fn rules_need_fileinto_and_imap4flags() {
    let (mut account, _) = imap_account(&sieve_login("fileinto vacation")).await;
    let probe = account.probe_sieve().await.unwrap();
    assert!(probe.offered);
    assert!(!probe.supports_rules());
    assert!(!account.sieve_supported());
    // The shell's remembered value is used without connecting.
    account.set_sieve(SieveProbe {
        offered: true,
        extensions: vec!["fileinto".into(), "imap4flags".into()],
    });
    assert!(account.sieve_supported());
}

#[tokio::test]
async fn a_refused_sieve_sign_in_is_not_a_wrong_password() {
    let sieve = include_str!("../fixtures/sieve-auth-refused.sieve");
    let (mut account, _) = imap_account(sieve).await;
    assert_eq!(
        account.probe_sieve().await,
        Err(MailError::Rejected("sieveSignIn".into()))
    );
    assert!(!account.sieve_supported());
    // Later calls open a new session, which the mock refuses as closed:
    // what matters is that a refused sign-in never reads as Authentication.
    let (mut account, _) = imap_account(sieve).await;
    account.set_sieve(SieveProbe {
        offered: true,
        extensions: vec!["fileinto".into(), "imap4flags".into()],
    });
    assert_eq!(
        account.sieve_scripts().await,
        Err(MailError::Rejected("sieveSignIn".into()))
    );
}

#[tokio::test]
async fn deleting_the_active_script_deactivates_it_first() {
    let sieve = format!(
        "{}C: LISTSCRIPTS\nS: \"nomailer-rules\" ACTIVE\nS: \"other\"\nS: OK\n\
         C: SETACTIVE \"\"\nS: OK\nC: DELETESCRIPT \"nomailer-rules\"\nS: OK\n\
         C: LISTSCRIPTS\nS: \"other\"\nS: OK\n\
         C: DELETESCRIPT \"nomailer-rules\"\nS: NO (NONEXISTENT) \"gone\"\n",
        sieve_login(EXTENSIONS)
    );
    let (mut account, mock) = imap_account(&sieve).await;
    account.delete_sieve_script("nomailer-rules").await.unwrap();
    // Gone already is not an error.
    account.delete_sieve_script("nomailer-rules").await.unwrap();
    // Another program's script is never deleted.
    assert_eq!(
        account.delete_sieve_script("other").await,
        Err(MailError::Rejected("foreignScript".into()))
    );
    assert_eq!(mock.remaining(), 0);
}

fn listed(text: &str) -> String {
    let mut t =
        "C: LISTSCRIPTS\nS: \"roundcube\" ACTIVE\nS: OK\nC: GETSCRIPT \"roundcube\"\nS: {#}\n"
            .to_owned();
    for line in text.split_terminator("\r\n") {
        t.push_str(&format!("L: {line}\n"));
    }
    t.push_str("S:\nS: OK\n");
    t
}

/// The core's rules sync and queue on an IMAP account (D72): the active
/// script webmail wrote is read, a rule is added, and the script is
/// written back under its own name with `PUTSCRIPT` alone: no `SETACTIVE`,
/// no `DELETESCRIPT`, the webmail rule byte for byte.
#[tokio::test]
async fn the_active_webmail_script_is_edited_in_place() {
    let rule = rule_set().rules.remove(0);
    let edit = RulesEdit {
        rows: vec![
            Row::Keep {
                block: 1,
                enabled: true,
            },
            Row::Rule {
                block: None,
                rule: rule.clone(),
            },
        ],
        blocked: None,
    };
    let written = Script::parse(FOREIGN).unwrap().apply(&edit, None).unwrap();
    assert!(written.starts_with("require [\"fileinto\",\"imap4flags\"];\r\n"));
    assert!(written.contains(FOREIGN.split_once("\r\n").unwrap().1));
    let mut sieve = sieve_login(EXTENSIONS);
    // The sync.
    sieve.push_str(&foreign_listed());
    // The save: read again, written in place, read back.
    sieve.push_str(&foreign_listed());
    sieve.push_str("C: PUTSCRIPT \"roundcube\" {#+}\n");
    for line in written.split_terminator("\r\n") {
        sieve.push_str(&format!("L: {line}\n"));
    }
    sieve.push_str("C:\nS: OK\n");
    sieve.push_str(&listed(&written));

    let (mut backend, mock) = imap_account(&sieve).await;
    let (store, id) = store();
    store
        .replace_mailboxes(
            id,
            &[
                RemoteMailbox {
                    access: None,
                    id: RemoteMailboxId("INBOX".into()),
                    name: "INBOX".into(),
                    parent: None,
                    role: Some(MailboxRole::Inbox),
                    can_hold_emails: true,
                    total_emails: None,
                    unread_emails: None,
                },
                RemoteMailbox {
                    access: None,
                    id: RemoteMailboxId("INBOX.Projects".into()),
                    name: "Projects".into(),
                    parent: Some(RemoteMailboxId("INBOX".into())),
                    role: None,
                    can_hold_emails: true,
                    total_emails: None,
                    unread_emails: None,
                },
            ],
        )
        .unwrap();
    backend.probe_sieve().await.unwrap();
    queue::sync_rules(&mut backend, &store, &Fixed, id)
        .await
        .unwrap();
    let state = store.rules(id).unwrap().unwrap();
    assert!(state.supported);
    assert_eq!(state.folder_separator, ".");
    assert_eq!(
        state.script,
        RulesScript::Script {
            name: "roundcube".into(),
            text: FOREIGN.into(),
            active: true,
        }
    );
    let view = queue::rules(&store, id).unwrap();
    assert_eq!(view.rows.len(), 1);
    assert!(view.rows[0].webmail, "not written the way nomailer writes");
    assert_eq!(view.rows[0].block, 1);

    let outcome = queue::save_rules(
        &store,
        &Fixed,
        id,
        &view.base,
        view.expected.as_deref(),
        &edit,
        false,
    )
    .unwrap();
    assert_eq!(outcome, queue::SaveOutcome::Queued);
    let report = queue::run_due(&mut backend, &store, &Fixed, id)
        .await
        .unwrap();
    assert_eq!(report.done, 1);
    assert!(store.operations(id).unwrap().is_empty());
    assert_eq!(mock.remaining(), 0);
    let sent = mock.received();
    assert!(!sent.iter().any(|c| c.starts_with(b"DELETESCRIPT")));
    assert!(!sent.iter().any(|c| c.starts_with(b"SETACTIVE")));
    assert_eq!(queue::rules(&store, id).unwrap().base, written);
}
