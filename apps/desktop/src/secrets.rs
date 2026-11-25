//! The shell's `SecretStore` (invariant 8): generic password items in the
//! macOS Keychain, the Windows Credential Manager, or the Secret Service on
//! Linux (GNOME Keyring, KWallet), all through the `keyring` crate (D54).
//! Other platforms report that no secret store is available. On Linux the
//! store fails with `Unavailable` when no Secret Service is running.
//!
//! `CachedSecrets` keeps what it has read in process memory for the rest of
//! the app run, so the Keychain is asked once per secret instead of on every
//! sync. Nothing is written anywhere but the wrapped store.

use std::collections::HashMap;

use nomailer_core::shell::SecretStore;
use nomailer_core::shell::secrets::SecretError;
use tokio::sync::Mutex;

/// The Keychain items of one keychain service name; see `config::locate`
/// for why a run with a data directory override uses another service.
pub struct Keychain {
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
        allow(dead_code)
    )]
    service: String,
}

impl Keychain {
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Keychain {
    fn entry(&self, key: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, key).map_err(unavailable)
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn unavailable(e: keyring::Error) -> SecretError {
    // The error text names the failure, never the secret.
    SecretError::Unavailable(e.to_string())
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl SecretStore for Keychain {
    async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        match self.entry(key)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(unavailable(e)),
        }
    }

    async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        self.entry(key)?.set_password(secret).map_err(unavailable)
    }

    async fn delete(&self, key: &str) -> Result<(), SecretError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(unavailable(e)),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn not_yet() -> SecretError {
    SecretError::Unavailable("no secret store on this platform yet".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl SecretStore for Keychain {
    async fn get(&self, _key: &str) -> Result<Option<String>, SecretError> {
        Err(not_yet())
    }

    async fn set(&self, _key: &str, _secret: &str) -> Result<(), SecretError> {
        Err(not_yet())
    }

    async fn delete(&self, _key: &str) -> Result<(), SecretError> {
        Err(not_yet())
    }
}

/// A `SecretStore` that remembers secrets in memory after the first read.
///
/// The lock is held while the wrapped store is read, so two tasks that need
/// the same secret at start-up cause one Keychain prompt, not two. There is
/// deliberately no `Debug` impl: the map holds secrets.
pub struct CachedSecrets<S> {
    inner: S,
    cache: Mutex<HashMap<String, String>>,
}

impl<S: SecretStore> CachedSecrets<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The wrapped store, for tests that look behind the cache.
    #[cfg(test)]
    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// Drops the remembered secret, so the next `get` reads the wrapped store
    /// again. Called when the server rejects the credentials.
    pub async fn forget(&self, key: &str) {
        self.cache.lock().await.remove(key);
    }
}

impl<S: SecretStore> SecretStore for CachedSecrets<S> {
    async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        let mut cache = self.cache.lock().await;
        if let Some(secret) = cache.get(key) {
            return Ok(Some(secret.clone()));
        }
        let secret = self.inner.get(key).await?;
        if let Some(secret) = &secret {
            cache.insert(key.to_owned(), secret.clone());
        }
        Ok(secret)
    }

    async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        let mut cache = self.cache.lock().await;
        // A failed write must not leave a stale value behind.
        cache.remove(key);
        self.inner.set(key, secret).await?;
        cache.insert(key.to_owned(), secret.to_owned());
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), SecretError> {
        let mut cache = self.cache.lock().await;
        cache.remove(key);
        self.inner.delete(key).await
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;

    /// A store that counts how often it is asked.
    #[derive(Default)]
    struct Counting {
        items: RefCell<HashMap<String, String>>,
        reads: Cell<u32>,
    }

    impl SecretStore for Counting {
        async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            self.reads.set(self.reads.get() + 1);
            Ok(self.items.borrow().get(key).cloned())
        }

        async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
            self.items.borrow_mut().insert(key.into(), secret.into());
            Ok(())
        }

        async fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.items.borrow_mut().remove(key);
            Ok(())
        }
    }

    fn run<F: std::future::Future>(f: F) -> F::Output {
        tauri::async_runtime::block_on(f)
    }

    #[test]
    fn reads_the_store_once_per_key() {
        let inner = Counting::default();
        inner.items.borrow_mut().insert("a".into(), "one".into());
        let cached = CachedSecrets::new(inner);
        assert_eq!(run(cached.get("a")), Ok(Some("one".into())));
        assert_eq!(run(cached.get("a")), Ok(Some("one".into())));
        assert_eq!(cached.inner.reads.get(), 1);
    }

    #[test]
    fn a_missing_secret_is_not_cached() {
        let cached = CachedSecrets::new(Counting::default());
        assert_eq!(run(cached.get("a")), Ok(None));
        run(cached.inner.set("a", "late")).unwrap();
        assert_eq!(run(cached.get("a")), Ok(Some("late".into())));
        assert_eq!(cached.inner.reads.get(), 2);
    }

    #[test]
    fn set_fills_the_cache_without_a_read() {
        let cached = CachedSecrets::new(Counting::default());
        run(cached.set("a", "one")).unwrap();
        assert_eq!(run(cached.get("a")), Ok(Some("one".into())));
        assert_eq!(cached.inner.reads.get(), 0);
    }

    #[test]
    fn forget_makes_the_next_get_read_again() {
        let cached = CachedSecrets::new(Counting::default());
        run(cached.set("a", "old")).unwrap();
        // The user changed the password elsewhere.
        run(cached.inner.set("a", "new")).unwrap();
        run(cached.forget("a"));
        assert_eq!(run(cached.get("a")), Ok(Some("new".into())));
        assert_eq!(cached.inner.reads.get(), 1);
    }

    #[test]
    fn delete_removes_the_cached_value() {
        let cached = CachedSecrets::new(Counting::default());
        run(cached.set("a", "one")).unwrap();
        run(cached.delete("a")).unwrap();
        assert_eq!(run(cached.get("a")), Ok(None));
    }
}
