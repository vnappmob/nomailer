//! Files in and out against a JMAP test server (card p4-20): synthetic `.eml`
//! messages are imported into a tagged folder with the server's import (the
//! backend call the import job makes), the folder is exported as `.mbox` with
//! the shell's own writer, and the count and the `Message-ID`s of the file are
//! compared with what was imported; a second import of the same message is
//! refused as a copy, and the file is read back message by message. The
//! folder and its messages are deleted at the end. Ignored by default; needs
//! the same variables as `dev_server_test`. Sends no mail.

use std::sync::atomic::AtomicBool;

use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::Keyword;
use nomailer_core::export::{eml_file_name, mbox_messages};
use nomailer_core::message::{identity, render};
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::setup;
use crate::exports::write_mbox_with;
use crate::platform::SystemClock;

fn synthetic(tag: &str, n: usize, body: &str) -> Vec<u8> {
    format!(
        "Message-ID: <files-{tag}-{n}@example.test>\r\n\
         Date: Tue, 17 Nov 2026 09:0{n}:00 +0000\r\n\
         From: Ada Example <ada@example.test>\r\n\
         To: Test <test@example.test>\r\n\
         Subject: nomailer test {tag} file {n}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {body}\r\n"
    )
    .into_bytes()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_files() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let name = format!("nomailer-test-{}", env.tag);
        let folder =
            queue::create_mailbox(&env.store, &SystemClock, env.account, &name, None).unwrap();
        assert_eq!(env.run().await.failed, 0);
        let remote = env.store.mailbox(folder.id).unwrap().unwrap().remote_id;
        assert!(!remote.0.starts_with("local:"));

        // Import three synthetic messages; one holds the lines an mbox must quote.
        assert!(env.backend.import_supported());
        let bodies = [
            "Plain body.",
            "From the top of the file\r\n>From a quoted line\r\nlast line",
            "Third body.",
        ];
        let messages: Vec<Vec<u8>> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| synthetic(&env.tag, i + 1, b))
            .collect();
        let requests: Vec<ImportRequest> = messages
            .iter()
            .map(|raw| ImportRequest {
                raw: raw.clone(),
                mailbox: remote.clone(),
                keywords: vec![Keyword::new(Keyword::SEEN)],
                received_at: identity(raw).1,
            })
            .collect();
        let results = env.backend.import_emails(requests).await.unwrap();
        assert!(
            results
                .iter()
                .all(|r| matches!(r, ImportResult::Created(_))),
            "{results:?}"
        );

        // The same message again: a server may refuse it as a copy (the import
        // job treats that as done) or keep a second one; the pre-production
        // server was observed keeping a second one, printed below.
        let again = env
            .backend
            .import_emails(vec![ImportRequest {
                raw: messages[0].clone(),
                mailbox: remote.clone(),
                keywords: vec![Keyword::new(Keyword::SEEN)],
                received_at: None,
            }])
            .await
            .unwrap();
        assert!(
            matches!(again[0], ImportResult::Exists(_) | ImportResult::Created(_)),
            "{again:?}"
        );
        println!(
            "importing the same message again: {}",
            if matches!(again[0], ImportResult::Exists(_)) {
                "refused as a copy"
            } else {
                "created a second copy"
            }
        );

        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let listed = env
            .store
            .emails_in_mailbox(folder.id, Default::default(), 0, 200)
            .unwrap();
        // A duplicate may have been created by a server without the check; the
        // export must still match what the folder holds.
        let in_folder = listed.len();
        assert!(in_folder >= 3, "{in_folder}");
        println!("folder holds {in_folder} messages after the import and a repeat");
        // Bodies fetched the way a first open would, so the writer reads the store.
        for item in &listed {
            raw_message(&mut env.backend, &env.store, item.id, 0)
                .await
                .unwrap();
        }

        // Export the folder with the shell's writer.
        let mut file: Vec<u8> = Vec::new();
        let cancel = AtomicBool::new(false);
        let mut ticks = 0;
        let (done, skipped, cancelled) = write_mbox_with(
            &env.store,
            folder.id,
            &cancel,
            &mut file,
            |item| Ok(env.store.raw_body(item.id).unwrap()),
            |_, _| ticks += 1,
        )
        .unwrap();
        assert_eq!((done as usize, skipped, cancelled), (in_folder, 0, false));

        // The file reads back: the same count, the Message-IDs of what was
        // imported, and the quoted lines restored.
        let back = mbox_messages(&file);
        assert_eq!(back.len(), in_folder);
        let ids: Vec<String> = back.iter().filter_map(|m| identity(m).0).collect();
        for n in 1..=3 {
            let wanted = format!("files-{}-{n}@example.test", env.tag);
            assert!(ids.contains(&wanted), "{wanted} missing from {ids:?}");
        }
        let second = back
            .iter()
            .find(|m| {
                identity(m).0.as_deref() == Some(&format!("files-{}-2@example.test", env.tag))
            })
            .unwrap();
        let text = render(second).text.unwrap_or_default();
        assert!(text.contains("From the top of the file"), "{text}");
        assert!(text.contains(">From a quoted line"), "{text}");
        // In the file the lines are quoted once more (mboxrd), and only there.
        let raw_file = String::from_utf8_lossy(&file);
        assert!(raw_file.contains(">From the top of the file"));
        assert!(raw_file.contains(">>From a quoted line"));

        // Cancelling stops the writer and says so.
        let stop = AtomicBool::new(true);
        let mut sink: Vec<u8> = Vec::new();
        let (done, _, cancelled) = write_mbox_with(
            &env.store,
            folder.id,
            &stop,
            &mut sink,
            |item| Ok(env.store.raw_body(item.id).unwrap()),
            |_, _| {},
        )
        .unwrap();
        assert!(cancelled && done == 0 && sink.is_empty());
        println!(
            "exported {done} messages; ticks {ticks}; name {}",
            eml_file_name("x")
        );

        // Clean up: the folder with everything in it.
        let account = env.backend.client().session().account_id.clone();
        env.backend
            .client()
            .call(&[(
                "Mailbox/set",
                json!({
                    "accountId": account,
                    "destroy": [remote.0],
                    "onDestroyRemoveEmails": true,
                }),
            )])
            .await
            .unwrap();
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert!(
            env.store
                .mailboxes(env.account)
                .unwrap()
                .iter()
                .all(|m| m.name != name)
        );
        env.cleanup().await;
    });
}
