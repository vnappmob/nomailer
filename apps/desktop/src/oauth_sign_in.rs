//! The steps of a Microsoft sign-in behind the commands (card ux-62, D84):
//! start (the browser), wait (the redirect and the code exchange) and
//! finish (the mailbox check, then the stored account or the new refresh
//! token). See "Microsoft 365 sign-in (card ux-62, D84)" in the
//! architecture document.

use nomailer_backend_imap::sign_in::{MICROSOFT_PERSONAL_TENANT, OAuthRefusal, oauth_refusal};
use nomailer_backend_imap::smtp::SMTP_AUTH_DISABLED;
use nomailer_backend_imap::{AccountAddress, Credential, ImapAccount, ImapSettings};
use nomailer_core::backend::mail::MailError;
use nomailer_core::model::{Account, AccountId, NewAccount};
use nomailer_core::oauth::{self, OAuthError};
use nomailer_core::shell::{Clock, SecretStore, Store};
use serde::{Deserialize, Serialize};

use crate::connector::TcpConnector;
use crate::mail::{self, App};
use crate::oauth::{Client, Purpose, Redeem, Redeemed, SIGN_IN_TIMEOUT, Served};
use crate::platform::{OsRandom, SystemClock};

/// What a sign-in is for, as the UI names it.
#[derive(Deserialize, Debug)]
#[serde(untagged, rename_all = "camelCase")]
pub enum Target {
    Add {
        server: String,
        email: String,
    },
    #[serde(rename_all = "camelCase")]
    Again {
        account_id: i64,
    },
}

/// Why a sign-in did not complete ("Errors shown to the user" in D84).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Problem {
    AdminApproval {
        consent_url: String,
    },
    Cancelled {
        after_request: bool,
    },
    Timeout,
    Network,
    WrongAccount {
        signed_in_as: String,
        expected: String,
    },
    ImapOff {
        personal: bool,
        server_says: Option<String>,
    },
    SmtpOff {
        server_says: Option<String>,
    },
    NotConfigured,
    Other {
        message: String,
    },
}

impl Problem {
    fn other(message: impl Into<String>) -> Self {
        Self::Other {
            message: message.into(),
        }
    }
}

/// Choices for finishing, after a problem the user chose to go past.
#[derive(Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct FinishOptions {
    pub use_signed_in: bool,
    pub without_sending: bool,
}

/// The finished sign-in.
pub enum Finished {
    Added(Account),
    SignedInAgain(AccountId),
}

fn purpose(app: &App, target: Target) -> Result<(Purpose, Client<'static>), Problem> {
    let (purpose, url) = match target {
        Target::Add { server, email } => {
            let email = email.trim().to_owned();
            if !AccountAddress::is_imap(&server) || !email.contains('@') {
                return Err(Problem::other("Check the email address and try again."));
            }
            (
                Purpose::Add {
                    server: server.clone(),
                    email,
                },
                server,
            )
        }
        Target::Again { account_id } => {
            let account = app
                .store
                .account(AccountId(account_id))
                .ok()
                .flatten()
                .filter(|a| AccountAddress::signs_in_with_oauth(&a.session_url))
                .ok_or_else(|| Problem::other("The account no longer exists."))?;
            (
                Purpose::Again {
                    account: account_id,
                    email: account.username.clone(),
                },
                account.session_url,
            )
        }
    };
    let client = mail::oauth_client(&url).map_err(|_| Problem::NotConfigured)?;
    Ok((purpose, client))
}

/// Starts a sign-in and opens the provider's page in the browser. A running
/// one is cancelled first.
pub async fn start(app: &App, target: Target) -> Result<(), Problem> {
    let (purpose, client) = purpose(app, target)?;
    let url = app
        .oauth
        .sign_ins
        .start(
            purpose,
            client.provider,
            client.client_id,
            &OsRandom,
            SIGN_IN_TIMEOUT,
        )
        .await
        .map_err(|_| Problem::Network)?;
    open(&url)
}

/// Opens the running sign-in's page again.
pub async fn reopen(app: &App) -> Result<(), Problem> {
    let url = app
        .oauth
        .sign_ins
        .url()
        .await
        .ok_or_else(|| Problem::other("The sign-in ended. Start it again."))?;
    open(&url)
}

fn open(url: &str) -> Result<(), Problem> {
    let parsed = tauri::Url::parse(url)
        .map_err(|_| Problem::other("The sign-in page could not be opened."))?;
    // Only the provider's own page (an `https:` address compiled in).
    if parsed.scheme() != "https" {
        return Err(Problem::other("The sign-in page could not be opened."));
    }
    crate::native::open_outside(&parsed).map_err(|_| {
        Problem::other("Your browser could not be opened. Choose Open the page again.")
    })
}

/// Ends the running sign-in.
pub async fn cancel(app: &App) {
    app.oauth.sign_ins.cancel().await;
}

/// The problem a refusal at the authorization or token endpoint shows.
fn refused(app: &App, client: &Client<'_>, email: &str, e: &OAuthError) -> Problem {
    crate::oauth::log_refusal("sign-in", e);
    let refusal = oauth_refusal(e);
    let admin = refusal == OAuthRefusal::AdminApproval;
    let after_request = app.oauth.sign_ins.was_admin(email);
    app.oauth.sign_ins.note_admin(email, admin);
    match refusal {
        OAuthRefusal::AdminApproval => Problem::AdminApproval {
            consent_url: client.provider.admin_consent_url(client.client_id),
        },
        OAuthRefusal::Cancelled => Problem::Cancelled { after_request },
        OAuthRefusal::Temporary => Problem::Network,
        OAuthRefusal::SignInAgain | OAuthRefusal::Other => {
            Problem::other("Microsoft did not complete the sign-in. Try again.")
        }
    }
}

/// Waits for the browser's answer and redeems the code. On success the
/// tokens wait in process memory for [`finish`]; returns the address the
/// user signed in as.
pub async fn wait(app: &App) -> Result<String, Problem> {
    let sign_ins = &app.oauth.sign_ins;
    let (id, served) = sign_ins
        .take_served()
        .await
        .ok_or_else(|| Problem::other("No sign-in is waiting."))?;
    let served = served.await.unwrap_or(Served::Cancelled);
    let Some((purpose, redirect_uri, verifier)) = sign_ins
        .with(id, |r| {
            (
                r.purpose.clone(),
                r.redirect_uri.clone(),
                std::mem::take(&mut r.verifier),
            )
        })
        .await
    else {
        // Replaced by a newer sign-in.
        return Err(Problem::Cancelled {
            after_request: false,
        });
    };
    let url = match &purpose {
        Purpose::Add { server, .. } => server.clone(),
        Purpose::Again { account, .. } => app
            .store
            .account(AccountId(*account))
            .ok()
            .flatten()
            .map(|a| a.session_url)
            .unwrap_or_default(),
    };
    let client = mail::oauth_client(&url).map_err(|_| Problem::NotConfigured)?;
    let email = purpose.email().to_owned();
    let ended = |problem: Problem| async move {
        sign_ins.cancel_id(id).await;
        Err(problem)
    };
    let code = match served {
        Served::Code(code) => code,
        Served::Error(e) => return ended(refused(app, &client, &email, &e)).await,
        Served::TimedOut => return ended(Problem::Timeout).await,
        Served::Cancelled => {
            return ended(Problem::Cancelled {
                after_request: false,
            })
            .await;
        }
    };
    let token = match crate::oauth::exchange_code(
        &app.http,
        &client,
        &code,
        &redirect_uri,
        &verifier,
    )
    .await
    {
        Ok(token) => token,
        Err(Redeem::Refused(e)) => return ended(refused(app, &client, &email, &e)).await,
        Err(Redeem::Unavailable(_)) => return ended(Problem::Network).await,
        Err(Redeem::Malformed(what)) => {
            crate::logging::warn("oauth", &format!("token answer not usable: {what}"));
            return ended(Problem::other(
                "Microsoft's answer could not be used. Try again.",
            ))
            .await;
        }
    };
    app.oauth.sign_ins.note_admin(&email, false);
    let claims = token
        .id_token
        .as_deref()
        .and_then(oauth::id_claims)
        .unwrap_or_default();
    let signed_in_as = claims.signed_in_as().unwrap_or(&email).to_owned();
    let received = SystemClock.now_unix_millis();
    sign_ins
        .with(id, |r| {
            r.redeemed = Some(Redeemed {
                token,
                claims,
                received,
            });
        })
        .await;
    Ok(signed_in_as)
}

/// Checks the mailbox with the token and stores the account (adding) or the
/// new refresh token (signing in again). A problem the user may go past
/// (`wrong_account`, `smtp_off`) keeps the tokens for a second call with
/// the matching option; any other ends the sign-in.
pub async fn finish(app: &App, options: &FinishOptions) -> Result<Finished, Problem> {
    let sign_ins = &app.oauth.sign_ins;
    let Some(running) = sign_ins.take().await else {
        return Err(Problem::other("The sign-in ended. Start it again."));
    };
    let Some(redeemed) = running.redeemed.as_ref() else {
        return Err(Problem::other("The sign-in ended. Start it again."));
    };
    let expected = running.purpose.email().to_owned();
    let signed_in_as = redeemed.claims.signed_in_as().map(str::to_owned);
    let wrong = signed_in_as
        .as_deref()
        .filter(|_| !redeemed.claims.is_address(&expected));
    let refresh = redeemed.token.refresh_token.clone().unwrap_or_default();
    let access = redeemed.token.access_token.clone();
    let personal = redeemed.claims.tid.as_deref() == Some(MICROSOFT_PERSONAL_TENANT);
    let outcome = match &running.purpose {
        Purpose::Again { account, .. } => {
            if let Some(signed_in_as) = wrong {
                return Err(Problem::WrongAccount {
                    signed_in_as: signed_in_as.to_owned(),
                    expected,
                });
            }
            // Nothing checks the mailbox here, so an answer that does not
            // say who signed in must not replace the account's sign-in.
            if signed_in_as.is_none() {
                crate::logging::warn("oauth", "the sign-in answer did not name the account");
                return Err(Problem::other(
                    "Microsoft did not say which account signed in. Try again.",
                ));
            }
            again(app, AccountId(*account), &refresh).await
        }
        Purpose::Add { server, .. } => {
            let email = match wrong {
                Some(other) if options.use_signed_in => other.to_owned(),
                Some(other) => {
                    let problem = Problem::WrongAccount {
                        signed_in_as: other.to_owned(),
                        expected,
                    };
                    sign_ins.put_back(running).await;
                    return Err(problem);
                }
                None => expected,
            };
            match add(app, server, &email, &access, &refresh, personal, options).await {
                Err(problem @ Problem::SmtpOff { .. }) => {
                    sign_ins.put_back(running).await;
                    return Err(problem);
                }
                other => other.map(Finished::Added),
            }
        }
    };
    if let Ok(done) = &outcome {
        let id = match done {
            Finished::Added(a) => a.id,
            Finished::SignedInAgain(id) => *id,
        };
        app.oauth
            .tokens
            .put(id.0, &redeemed.token, redeemed.received)
            .await;
    }
    outcome
}

async fn again(app: &App, id: AccountId, refresh: &str) -> Result<Finished, Problem> {
    if refresh.is_empty() {
        return Err(no_refresh());
    }
    let account = app
        .store
        .account(id)
        .ok()
        .flatten()
        .ok_or_else(|| Problem::other("The account no longer exists."))?;
    app.secrets
        .set(&account.secret_key(), refresh)
        .await
        .map_err(|_| Problem::other("Could not save the sign-in in the Keychain. Try again."))?;
    mail::forget_sessions(app, id).await;
    let _ = nomailer_core::queue::retry_after_sign_in(&app.store, &SystemClock, id);
    app.wake_queue();
    crate::logging::info("oauth", &format!("account {}: signed in again", id.0));
    Ok(Finished::SignedInAgain(id))
}

fn no_refresh() -> Problem {
    crate::logging::warn("oauth", "the token answer had no refresh token");
    Problem::other("Microsoft did not let NoMailer stay signed in. Try again.")
}

async fn add(
    app: &App,
    server: &str,
    email: &str,
    access: &str,
    refresh: &str,
    personal: bool,
    options: &FinishOptions,
) -> Result<Account, Problem> {
    if refresh.is_empty() {
        return Err(no_refresh());
    }
    let mut address = AccountAddress::parse(server)
        .map_err(|_| Problem::other("The server address is not valid."))?;
    address.address = email.to_owned();
    let settings = ImapSettings {
        address: address.clone(),
        user: email.to_owned(),
        credential: Credential::Bearer(access.to_owned()),
        name: None,
    };
    let imap = ImapAccount::connect_reporting(TcpConnector, settings, OsRandom, SystemClock)
        .await
        .map_err(|e| {
            crate::logging::warn(
                "oauth",
                &format!("signing in to IMAP with the token failed: {}", e.error),
            );
            match e.error {
                MailError::Authentication => Problem::ImapOff {
                    personal,
                    server_says: e.server_says,
                },
                MailError::Network(_) => Problem::Network,
                other => Problem::other(mail::mail_error(&other)),
            }
        })?;
    let submission = imap.check_submission_reporting().await;
    imap.logout().await;
    let sending_off = match submission {
        Ok(()) => false,
        Err(e) if e.error == MailError::Rejected(SMTP_AUTH_DISABLED.into()) => {
            if !options.without_sending {
                return Err(Problem::SmtpOff {
                    server_says: e.server_says,
                });
            }
            true
        }
        Err(e) => {
            crate::logging::warn(
                "oauth",
                &format!("signing in to SMTP with the token failed: {}", e.error),
            );
            return Err(match e.error {
                MailError::Network(_) => Problem::Network,
                other => Problem::other(mail::mail_error(&other)),
            });
        }
    };
    if app
        .store
        .accounts()
        .unwrap_or_default()
        .iter()
        .any(|a| a.username.eq_ignore_ascii_case(email) && a.session_url == address.to_oauth_url())
    {
        return Err(Problem::other("This account is already in NoMailer."));
    }
    let account = mail::store_new_account(
        app,
        &NewAccount {
            name: email.to_owned(),
            session_url: address.to_oauth_url(),
            username: email.to_owned(),
        },
        refresh,
    )
    .await
    .map_err(Problem::other)?;
    if sending_off {
        let _ = app.settings.update(|s| {
            if !s.sending_off.contains(&account.id.0) {
                s.sending_off.push(account.id.0);
            }
        });
    }
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_options_read_as_the_bridge_sends_them() {
        let add: Target = serde_json::from_str(
            r#"{"server":"imaps://imap.example.test","email":"u@example.test"}"#,
        )
        .unwrap();
        assert!(matches!(add, Target::Add { .. }));
        let again: Target = serde_json::from_str(r#"{"accountId":7}"#).unwrap();
        assert!(matches!(again, Target::Again { account_id: 7 }));
        let o: FinishOptions = serde_json::from_str(r#"{"withoutSending":true}"#).unwrap();
        assert!(o.without_sending && !o.use_signed_in);
        let o: FinishOptions = serde_json::from_str("{}").unwrap();
        assert!(!o.without_sending && !o.use_signed_in);
    }

    #[test]
    fn problems_serialize_as_the_bridge_reads_them() {
        let json = |p: Problem| serde_json::to_string(&p).unwrap();
        assert_eq!(
            json(Problem::AdminApproval {
                consent_url: "https://login.example.test/a".into()
            }),
            r#"{"kind":"admin_approval","consentUrl":"https://login.example.test/a"}"#
        );
        assert_eq!(
            json(Problem::Cancelled {
                after_request: true
            }),
            r#"{"kind":"cancelled","afterRequest":true}"#
        );
        assert_eq!(json(Problem::Timeout), r#"{"kind":"timeout"}"#);
        assert_eq!(
            json(Problem::WrongAccount {
                signed_in_as: "a@example.test".into(),
                expected: "b@example.test".into()
            }),
            r#"{"kind":"wrong_account","signedInAs":"a@example.test","expected":"b@example.test"}"#
        );
        assert_eq!(
            json(Problem::ImapOff {
                personal: true,
                server_says: None
            }),
            r#"{"kind":"imap_off","personal":true,"serverSays":null}"#
        );
        assert_eq!(json(Problem::NotConfigured), r#"{"kind":"not_configured"}"#);
    }
}
