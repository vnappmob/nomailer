//! Connecting an account that signed in through the browser's OAuth flow.
//! The page owns the tokens (architecture document, "P4: web sign-in"); the
//! core asks it for one each time it connects and keeps it only for that
//! connection. When the server refuses a token the page still thinks valid
//! (revoked, or expired early), the page is asked to renew that token and the
//! connection is tried once more (card p4-09).

use std::future::Future;

use nomailer_backend_jmap::JmapMailBackend;
use nomailer_core::backend::mail::{ErrorKind, MailError};
use nomailer_core::shell::HttpClient;

/// Why the page gave no access token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenError {
    /// User-facing text.
    pub message: String,
    /// The token endpoint could not be reached or failed; the sign-in still
    /// holds and a later attempt may work. Otherwise the user has to sign in
    /// again.
    pub transient: bool,
}

impl TokenError {
    /// The error a rejected token request of the page stands for: its
    /// `transient` flag and its message, either of which may be missing.
    #[must_use]
    pub fn from_page(transient: Option<bool>, message: Option<String>) -> Self {
        Self {
            message: message.unwrap_or_else(|| "You are not signed in. Sign in again.".to_owned()),
            transient: transient.unwrap_or(false),
        }
    }

    /// A lost connection to the token endpoint is not a refused sign-in:
    /// the sign-in banner is for the latter only.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        if self.transient {
            ErrorKind::Network
        } else {
            ErrorKind::Auth
        }
    }
}

/// Where access tokens come from: the page's sign-in session.
pub trait TokenSource {
    /// A valid access token. `rejected` is a token the server has just
    /// refused; the source renews it unless it already holds a newer one.
    fn token(&self, rejected: Option<&str>) -> impl Future<Output = Result<String, TokenError>>;
}

/// Why a Bearer connection failed.
#[derive(Debug, PartialEq)]
pub enum BearerError {
    Token(TokenError),
    Mail(MailError),
}

/// Connects with a Bearer token from `tokens`. A token the server refuses is
/// renewed and the connection tried once more; a second refusal, or any
/// other error, is returned as it is.
///
/// # Errors
///
/// See [`BearerError`].
pub async fn connect_bearer<H: HttpClient + Copy>(
    http: H,
    server: &str,
    tokens: &impl TokenSource,
) -> Result<JmapMailBackend<H>, BearerError> {
    let token = tokens.token(None).await.map_err(BearerError::Token)?;
    match JmapMailBackend::connect_bearer(http, server, &token).await {
        Err(MailError::Authentication) => {
            let renewed = tokens
                .token(Some(&token))
                .await
                .map_err(BearerError::Token)?;
            JmapMailBackend::connect_bearer(http, server, &renewed)
                .await
                .map_err(BearerError::Mail)
        }
        other => other.map_err(BearerError::Mail),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};

    use super::*;
    use crate::pim::testutil::block_on;

    const SERVER: &str = "https://mail.example.test";
    const SESSION: &[u8] = include_bytes!("../../backend-jmap/fixtures/session.json");

    #[derive(Default)]
    struct Scripted {
        responses: RefCell<VecDeque<Result<HttpResponse, HttpError>>>,
        sent: RefCell<Vec<HttpRequest>>,
    }

    impl Scripted {
        fn answer(&self, status: u16, body: &[u8]) -> &Self {
            self.responses.borrow_mut().push_back(Ok(HttpResponse {
                status,
                headers: Vec::new(),
                body: body.to_vec(),
            }));
            self
        }

        fn authorizations(&self) -> Vec<String> {
            self.sent
                .borrow()
                .iter()
                .filter_map(|r| {
                    r.headers
                        .iter()
                        .find(|(k, _)| k == "Authorization")
                        .map(|(_, v)| v.clone())
                })
                .collect()
        }
    }

    impl HttpClient for &Scripted {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.sent.borrow_mut().push(request);
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or(Err(HttpError::Network("no scripted response".into())))
        }
    }

    /// Hands out tokens from a script and records what it was asked.
    #[derive(Default)]
    struct Tokens {
        answers: RefCell<VecDeque<Result<String, TokenError>>>,
        asked: RefCell<Vec<Option<String>>>,
    }

    impl Tokens {
        fn with(answers: Vec<Result<&str, TokenError>>) -> Self {
            Self {
                answers: RefCell::new(answers.into_iter().map(|a| a.map(str::to_owned)).collect()),
                asked: RefCell::default(),
            }
        }
    }

    impl TokenSource for Tokens {
        async fn token(&self, rejected: Option<&str>) -> Result<String, TokenError> {
            self.asked.borrow_mut().push(rejected.map(str::to_owned));
            self.answers.borrow_mut().pop_front().unwrap_or_else(|| {
                Err(TokenError {
                    message: "no scripted token".into(),
                    transient: false,
                })
            })
        }
    }

    fn refused() -> TokenError {
        TokenError {
            message: "Your sign-in has expired. Sign in again.".into(),
            transient: false,
        }
    }

    #[test]
    fn a_page_error_marked_transient_is_a_network_problem_and_others_a_refused_sign_in() {
        let lost = TokenError::from_page(
            Some(true),
            Some("Could not reach the server to sign in.".into()),
        );
        assert!(lost.transient);
        assert_eq!(lost.kind(), ErrorKind::Network);
        assert_eq!(lost.message, "Could not reach the server to sign in.");
        let refused = TokenError::from_page(
            Some(false),
            Some("Your sign-in has expired. Sign in again.".into()),
        );
        assert_eq!(refused.kind(), ErrorKind::Auth);
        // No flag (a plain Error, or a value that is not one) is a refusal.
        let plain = TokenError::from_page(None, None);
        assert!(!plain.transient);
        assert_eq!(plain.kind(), ErrorKind::Auth);
        assert_eq!(plain.message, "You are not signed in. Sign in again.");
    }

    #[test]
    fn an_accepted_token_is_used_once_and_not_renewed() {
        let http = Scripted::default();
        http.answer(200, SESSION);
        let tokens = Tokens::with(vec![Ok("a1")]);
        let backend = block_on(connect_bearer(&http, SERVER, &tokens)).unwrap();
        assert_eq!(backend.client().session().account_id, "c");
        assert_eq!(http.authorizations(), ["Bearer a1"]);
        assert_eq!(*tokens.asked.borrow(), [None]);
    }

    #[test]
    fn a_refused_token_is_renewed_and_the_connection_tried_once_more() {
        let http = Scripted::default();
        http.answer(401, b"").answer(200, SESSION);
        let tokens = Tokens::with(vec![Ok("a1"), Ok("a2")]);
        block_on(connect_bearer(&http, SERVER, &tokens)).unwrap();
        assert_eq!(http.authorizations(), ["Bearer a1", "Bearer a2"]);
        assert_eq!(*tokens.asked.borrow(), [None, Some("a1".to_owned())]);
    }

    #[test]
    fn a_second_refusal_is_not_retried_again() {
        let http = Scripted::default();
        http.answer(401, b"").answer(401, b"").answer(200, SESSION);
        let tokens = Tokens::with(vec![Ok("a1"), Ok("a2"), Ok("a3")]);
        let err = block_on(connect_bearer(&http, SERVER, &tokens)).unwrap_err();
        assert_eq!(err, BearerError::Mail(MailError::Authentication));
        assert_eq!(http.authorizations().len(), 2);
        assert_eq!(tokens.asked.borrow().len(), 2);
    }

    #[test]
    fn a_refused_renewal_ends_the_attempt_with_the_sign_in_error() {
        let http = Scripted::default();
        http.answer(401, b"");
        let tokens = Tokens::with(vec![Ok("a1"), Err(refused())]);
        let err = block_on(connect_bearer(&http, SERVER, &tokens)).unwrap_err();
        assert_eq!(err, BearerError::Token(refused()));
        assert_eq!(http.authorizations(), ["Bearer a1"]);
    }

    #[test]
    fn no_token_means_no_request() {
        let http = Scripted::default();
        let lost = TokenError {
            message: "Could not reach the server to sign in.".into(),
            transient: true,
        };
        let tokens = Tokens::with(vec![Err(lost.clone())]);
        let err = block_on(connect_bearer(&http, SERVER, &tokens)).unwrap_err();
        assert_eq!(err, BearerError::Token(lost));
        assert!(http.sent.borrow().is_empty());
    }

    #[test]
    fn other_failures_are_not_a_reason_to_renew() {
        let http = Scripted::default();
        http.responses
            .borrow_mut()
            .push_back(Err(HttpError::Network("offline".into())));
        let tokens = Tokens::with(vec![Ok("a1"), Ok("a2")]);
        let err = block_on(connect_bearer(&http, SERVER, &tokens)).unwrap_err();
        assert!(matches!(err, BearerError::Mail(MailError::Network(_))));
        assert_eq!(*tokens.asked.borrow(), [None]);
    }
}
