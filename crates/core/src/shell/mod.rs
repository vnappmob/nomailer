//! Services the core needs from its host, defined as traits.
//!
//! The desktop shell implements them with native APIs and the web shell with
//! browser APIs. Only the definitions live here; the core contains no
//! implementation, so it stays portable to `wasm32`.
//!
//! The method sets are provisional. They are filled in as the features that
//! need them are built, starting in phase P1.
//!
//! Async methods return plain futures without a `Send` bound and do not name
//! an executor, so the core does not depend on any async runtime.

pub mod conditions;
pub mod dns;
pub mod http;
pub mod log;
pub mod persistence;
pub mod random;
pub mod secrets;
pub mod time;

pub use conditions::{BackgroundConditions, UnknownConditions};
pub use dns::Dns;
pub use http::HttpClient;
pub use log::{Level, Log, NoLog};
pub use persistence::{Correspondent, RecipientTally, Store};
pub use random::Random;
pub use secrets::SecretStore;
pub use time::Clock;
