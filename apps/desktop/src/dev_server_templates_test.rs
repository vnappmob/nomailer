//! Templates and quick text end to end against a JMAP test server (card
//! ux-57, D62), through the shell's real HTTP client, the core's queue and
//! SQLite stores. Ignored by default; needs the same variables as
//! `dev_server_test`. It sends no mail. It saves a tagged template (with a
//! picture and a recipient), checks the server holds one marked message in
//! the `Templates` folder, that the mail sync leaves it out, that a fresh
//! store reads it back, that an edit replaces the copy and that a deletion
//! removes it. It prints booleans and counts only and always deletes what
//! it created (the folder, if the test created it, stays and is empty).

use nomailer_core::backend::mail::{MailBackend, PageRequest, RemoteEmailId};
use nomailer_core::model::NewAccount;
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_core::templates::{self, TemplateInput, TemplateKind};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// A one-pixel PNG, as the template editor holds a picture.
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// The ids and keywords of the messages in the Templates folder whose
/// template name starts with `prefix`.
async fn copies(env: &mut Env, prefix: &str) -> Vec<(RemoteEmailId, bool)> {
    let Some(folder) = env
        .backend
        .list_mailboxes()
        .await
        .unwrap()
        .into_iter()
        .find(templates::is_folder)
    else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    let mut after = None;
    loop {
        let page = env
            .backend
            .list_emails(&folder.id, &PageRequest { limit: 100, after })
            .await
            .unwrap();
        ids.extend(page.emails.into_iter().map(|e| (e.id, e.keywords)));
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    let mut found = Vec::new();
    for (id, keywords) in ids {
        let raw = env.backend.fetch_raw(&id).await.unwrap();
        if templates::parse_message(&raw, false).is_some_and(|p| p.name.starts_with(prefix)) {
            let marked = keywords.iter().any(|k| k.as_str() == templates::KEYWORD);
            found.push((id, marked));
        }
    }
    found
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_templates() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let name = format!("nomailer test {} template", env.tag);
        let outcome: Result<(), String> = async {
            let input = TemplateInput {
                kind: TemplateKind::Template,
                name: name.clone(),
                subject: "Weekly status".into(),
                html: format!("<p>Hello <b>team</b></p><p><img src=\"{PIXEL}\" alt=\"logo\"></p>"),
                to: "Team <team@example.test>".into(),
                cc: String::new(),
                bcc: String::new(),
                trigger: None,
            };
            let id = templates::save(
                &env.store,
                &SystemClock,
                &OsRandom,
                env.account,
                None,
                &input,
            )
            .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not file the template".into());
            }
            let held = copies(&mut env, &name).await;
            eprintln!("copies on the server after the save: {}", held.len());
            if held.len() != 1 {
                return Err(format!("expected one copy, found {}", held.len()));
            }
            let marked = held[0].1;
            eprintln!("marker keyword kept by the server: {marked}");
            if !marked {
                return Err("the server did not keep the marker keyword".into());
            }

            // The mail sync leaves the folder and the message out.
            sync_account(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let shown = env
                .store
                .mailboxes(env.account)
                .unwrap()
                .iter()
                .any(|m| templates::FOLDER_NAME.eq_ignore_ascii_case(&m.name));
            let stored = env
                .store
                .email_by_remote(env.account, &held[0].0)
                .unwrap()
                .is_some();
            eprintln!("folder shown in mail: {shown}; message in the mail store: {stored}");
            if shown || stored {
                return Err("templates reached the mail store".into());
            }

            // A fresh store (another device) reads it back.
            let fresh = SqliteStore::open_in_memory().unwrap();
            let fresh_account = fresh
                .create_account(&NewAccount {
                    name: "fresh".into(),
                    session_url: "https://mail.example.test/session".into(),
                    username: "fresh@example.test".into(),
                })
                .unwrap();
            templates::sync(&mut env.backend, &fresh, fresh_account)
                .await
                .map_err(|e| e.to_string())?;
            let read = fresh
                .templates(fresh_account)
                .unwrap()
                .into_iter()
                .find(|t| t.name == name)
                .ok_or("a fresh store did not read the template back")?;
            let same = read.subject == "Weekly status"
                && read
                    .to
                    .first()
                    .is_some_and(|a| a.email == "team@example.test")
                && read.html.contains("<b>team</b>")
                && read.html.contains("data:image/png;base64,");
            eprintln!("fresh store read it back intact: {same}");
            if !same {
                return Err("the template read back differs".into());
            }

            // An edit replaces the server copy.
            let edited = TemplateInput {
                subject: "Weekly status v2".into(),
                ..input
            };
            templates::save(
                &env.store,
                &SystemClock,
                &OsRandom,
                env.account,
                Some(id),
                &edited,
            )
            .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not file the edit".into());
            }
            let held = copies(&mut env, &name).await;
            eprintln!("copies on the server after the edit: {}", held.len());
            if held.len() != 1 {
                return Err(format!(
                    "expected one copy after the edit, found {}",
                    held.len()
                ));
            }
            templates::sync(&mut env.backend, &fresh, fresh_account)
                .await
                .map_err(|e| e.to_string())?;
            let subject = fresh
                .templates(fresh_account)
                .unwrap()
                .into_iter()
                .find(|t| t.name == name)
                .map(|t| t.subject);
            if subject.as_deref() != Some("Weekly status v2") {
                return Err("a fresh store did not read the edit".into());
            }

            // A deletion removes it everywhere.
            templates::delete(&env.store, &SystemClock, id).map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not remove the template".into());
            }
            let held = copies(&mut env, &name).await;
            eprintln!("copies on the server after the deletion: {}", held.len());
            if !held.is_empty() {
                return Err("the copy is still on the server".into());
            }
            templates::sync(&mut env.backend, &fresh, fresh_account)
                .await
                .map_err(|e| e.to_string())?;
            if fresh
                .templates(fresh_account)
                .unwrap()
                .iter()
                .any(|t| t.name == name)
            {
                return Err("a fresh store still has the deleted template".into());
            }
            Ok(())
        }
        .await;

        // Always remove what the test made.
        let left = copies(&mut env, "nomailer test").await;
        if !left.is_empty() {
            let account = env.backend.client().session().account_id.clone();
            let ids: Vec<String> = left.into_iter().map(|c| c.0.0).collect();
            env.backend
                .client()
                .call(&[("Email/set", json!({ "accountId": account, "destroy": ids }))])
                .await
                .unwrap();
        }
        outcome.unwrap();
    });
}
