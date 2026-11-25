//! Server discovery through the shell's real HTTP client and DNS resolver.
//! Ignored by default; run with `NOMAILER_DEV_EMAIL=… cargo test -p
//! nomailer-desktop -- --ignored --nocapture dev_server_discovery`. Optional
//! `NOMAILER_DEV_EXPECT=<host>` asserts which host is found. Sends no
//! password; prints what was tried. Then runs the autoconfig lookup (card
//! p2-auto-01) for the same address and prints what it tried and chose.

use nomailer_backend_jmap::discovery::{Discovery, discover};

use crate::dns::SystemDns;
use crate::http::ReqwestHttp;

#[test]
#[ignore = "needs a domain with a JMAP server"]
fn dev_server_discovery_reports_what_was_tried() {
    let email = std::env::var("NOMAILER_DEV_EMAIL").expect("set NOMAILER_DEV_EMAIL");
    let expect = std::env::var("NOMAILER_DEV_EXPECT").ok();
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let dns = SystemDns::new();
        let (found, tried) = match discover(&http, &dns, &crate::platform::SystemClock, &email)
            .await
            .unwrap()
        {
            Discovery::Found { candidate, tried } => (Some(candidate), tried),
            Discovery::NotFound { tried } => (None, tried),
        };
        for attempt in &tried {
            println!("tried {} -> {}", attempt.url, attempt.result);
        }
        println!("found: {found:?}");
        let autoconfig =
            nomailer_core::autoconfig::discover(&http, &dns, &crate::platform::SystemClock, &email)
                .await;
        match &autoconfig {
            Some(nomailer_core::autoconfig::Discovery::Found {
                settings,
                url,
                via,
                tried,
            }) => {
                for attempt in tried {
                    println!("autoconfig tried {} -> {}", attempt.url, attempt.result);
                }
                println!(
                    "autoconfig found at {url} ({}): {:?} {}:{} {:?}, SMTP {}:{} {:?}",
                    via.describe(),
                    settings.incoming.protocol,
                    settings.incoming.host,
                    settings.incoming.port,
                    settings.incoming.security,
                    settings.outgoing.host,
                    settings.outgoing.port,
                    settings.outgoing.security,
                );
            }
            Some(nomailer_core::autoconfig::Discovery::NotFound { tried }) => {
                for attempt in tried {
                    println!("autoconfig tried {} -> {}", attempt.url, attempt.result);
                }
                println!("autoconfig: nothing found");
            }
            None => println!("autoconfig: not an email address"),
        }
        if let Some(expected) = expect {
            let autoconfig_host = match autoconfig {
                Some(nomailer_core::autoconfig::Discovery::Found { settings, .. }) => {
                    Some(settings.incoming.host)
                }
                _ => None,
            };
            assert_eq!(found.map(|c| c.host).or(autoconfig_host), Some(expected));
        }
    });
}

/// One address of a real server, for example its `/.well-known/jmap`:
/// `NOMAILER_DEV_PROBE_URL=… cargo test -p nomailer-desktop -- --ignored
/// dev_server_probe`. Sends no password.
#[test]
#[ignore = "needs a JMAP server"]
fn dev_server_probe_accepts_the_server() {
    let url = std::env::var("NOMAILER_DEV_PROBE_URL").expect("set NOMAILER_DEV_PROBE_URL");
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let session = nomailer_backend_jmap::discovery::probe(&http, &url)
            .await
            .unwrap();
        println!("session address after redirects: {session}");
        assert!(session.starts_with("https://"));
    });
}
