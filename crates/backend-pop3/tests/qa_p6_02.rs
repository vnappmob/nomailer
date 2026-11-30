//! QA probes for card p6-02 (D73): the stored warning about webmail filters
//! must survive a read that failed for a passing reason.

use std::time::Duration;

use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::model::NewAccount;
use nomailer_core::shell::{Clock, Store};
use nomailer_store_mem::MemStore;

struct Fixed;
impl Clock for Fixed {
    fn now_unix_millis(&self) -> i64 {
        1_800_000_000_000
    }
    async fn sleep(&self, _: Duration) {}
}

const SCRIPT: &str = "require [\"fileinto\"];\n# rule:[Newsletters]\nif header :contains \"subject\" \"newsletter\"\n{\n\tfileinto \"Newsletters\";\n}\n";

/// A POP3-like backend whose ManageSieve read can be made to fail.
struct Fake {
    fail: bool,
}
impl SieveScripts for Fake {
    fn rules_run_locally(&self) -> bool {
        true
    }
    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        if self.fail {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(vec![SieveScriptInfo {
            id: "roundcube".into(),
            name: "roundcube".into(),
            active: true,
        }])
    }
    async fn sieve_content(&mut self, _: &str) -> Result<String, MailError> {
        Ok(SCRIPT.into())
    }
}

#[tokio::test]
async fn a_failed_read_keeps_the_last_warning() {
    let store = MemStore::new();
    let account = store
        .create_account(&NewAccount {
            name: "u@example.test".into(),
            session_url: "pop3s://pop.example.test".into(),
            username: "u@example.test".into(),
        })
        .expect("account");
    let mut backend = Fake { fail: false };
    nomailer_core::queue::sync_rules(&mut backend, &store, &Fixed, account)
        .await
        .expect("read");
    let view = nomailer_core::queue::rules(&store, account).expect("view");
    assert_eq!(view.webmail_filters.len(), 1, "the filter is listed");

    // Six hours later the server is briefly unreachable.
    backend.fail = true;
    nomailer_core::queue::sync_rules(&mut backend, &store, &Fixed, account)
        .await
        .expect("sync");
    let view = nomailer_core::queue::rules(&store, account).expect("view");
    assert_eq!(
        view.webmail_filters.len(),
        1,
        "a passing network error must not erase the warning for the next six hours"
    );
}
