//! Automatic replies end to end against a JMAP test server, through the
//! shell's real HTTP client, the core's queue and a SQLite store. Ignored by
//! default; needs the same variables as `dev_server_test`. It sends two
//! messages to the test account itself, deletes them at the end and always
//! leaves the automatic reply switched off.

use std::time::Duration;

use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::compose::sanitize_composed;
use nomailer_core::model::DraftContent;
use nomailer_core::queue;
use nomailer_core::shell::Clock;
use nomailer_store_sqlite::SqliteStore;

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

const HOUR_MS: i64 = 3_600_000;

/// Sends a message to the test account itself and returns how many
/// messages with `reply_subject` the account holds after waiting for the
/// delivery of the original and a possible reply.
async fn send_and_look(env: &mut Env, subject: &str, reply_subject: &str) -> usize {
    let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
    let content: DraftContent = env.content(subject, &sanitize_composed("<p>ping</p>"));
    queue::send_draft(&env.store, &SystemClock, draft, content).unwrap();
    assert_eq!(env.run().await.done, 1);
    let delivered = env.wait_until(|c| c.len() >= 2).await;
    assert!(delivered.len() >= 2, "the sent message was not delivered");
    // Give the server time to answer, then count.
    for _ in 0..15 {
        if !env.copies_matching(reply_subject).await.is_empty() {
            break;
        }
        SystemClock.sleep(Duration::from_secs(1)).await;
    }
    env.copies_matching(reply_subject).await.len()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_auto_replies() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        queue::sync_auto_replies(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let view = queue::auto_replies(&env.store, env.account).unwrap();
        assert!(view.supported, "the server must offer automatic replies");
        let subject = format!("nomailer test {} auto", env.tag);
        let now = SystemClock.now_unix_millis();
        // Whole seconds only: the server stores dates to the second.
        let now = now - now % 1000;

        let outcome: Result<(Vec<AutoReplySettings>, usize, usize), String> = async {
            let window = |from: i64, until: i64| AutoReplySettings {
                enabled: true,
                from: Some(from),
                until: Some(until),
                subject: Some(subject.clone()),
                text: Some("I am away; this is an automatic reply from a test.".into()),
                html: None,
            };

            // 1. Enabled, but the window starts in the future: no reply, and
            // the settings read back equal what was saved.
            let future = window(now + 24 * HOUR_MS, now + 48 * HOUR_MS);
            queue::save_auto_replies(&env.store, &SystemClock, env.account, future.clone())
                .map_err(|e| e.to_string())?;
            let view = queue::auto_replies(&env.store, env.account).map_err(|e| e.to_string())?;
            if !view.pending || view.settings != future {
                return Err(format!("local state after save: {view:?}"));
            }
            if env.run().await.done != 1 {
                return Err("the queue did not send the save".into());
            }
            let read_back_future = env
                .backend
                .get_auto_replies()
                .await
                .map_err(|e| e.to_string())?;
            let outside = send_and_look(&mut env, "outside window", &subject).await;

            // 2. A window that includes now.
            let current = window(now - HOUR_MS, now + 24 * HOUR_MS);
            queue::save_auto_replies(&env.store, &SystemClock, env.account, current.clone())
                .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not send the second save".into());
            }
            let read_back_current = env
                .backend
                .get_auto_replies()
                .await
                .map_err(|e| e.to_string())?;
            let inside = send_and_look(&mut env, "inside window", &subject).await;
            Ok((vec![read_back_future, read_back_current], outside, inside))
        }
        .await;

        // Always switch it off again, whatever happened above.
        queue::save_auto_replies(
            &env.store,
            &SystemClock,
            env.account,
            AutoReplySettings::default(),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);
        let off = env.backend.get_auto_replies().await.unwrap();
        env.cleanup().await;
        assert!(
            !off.enabled,
            "the automatic reply must be off again: {off:?}"
        );

        let (read_back, outside, inside) = outcome.unwrap();
        assert!(read_back[0].enabled && read_back[1].enabled);
        assert_eq!(read_back[0].from, Some(now + 24 * HOUR_MS));
        assert_eq!(read_back[0].until, Some(now + 48 * HOUR_MS));
        assert_eq!(read_back[1].from, Some(now - HOUR_MS));
        assert_eq!(read_back[1].until, Some(now + 24 * HOUR_MS));
        assert_eq!(read_back[1].subject.as_deref(), Some(subject.as_str()));
        assert_eq!(outside, 0, "no reply is sent outside the window");
        // Reported, not asserted: a server may suppress a reply to the
        // account's own address.
        println!("auto replies received to a message sent inside the window: {inside}");
    });
}
