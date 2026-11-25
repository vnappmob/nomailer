//! Secret storage supplied by the shell.
//!
//! Secrets live only in the OS secret store, never in the local database,
//! logs or diagnostic reports (architecture invariant 8).

use std::future::Future;

/// Why a secret store operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// The secret store is locked or access was denied.
    Unavailable(String),
}

/// Stores passwords and tokens outside the core.
pub trait SecretStore {
    /// Returns the secret stored under `key`, or `None` if there is none.
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<String>, SecretError>>;

    /// Stores `secret` under `key`, replacing any previous value.
    fn set(&self, key: &str, secret: &str) -> impl Future<Output = Result<(), SecretError>>;

    /// Removes the secret stored under `key`, if any.
    fn delete(&self, key: &str) -> impl Future<Output = Result<(), SecretError>>;
}
