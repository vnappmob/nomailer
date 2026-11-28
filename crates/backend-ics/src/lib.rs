//! Read-only calendar subscriptions: a published iCalendar file (`webcal:`
//! or `https:`) as the one calendar of an account without mail (card l-01,
//! D59).
//!
//! The file is fetched through the shell's `HttpClient` and read with the
//! core's iCalendar reader, so this crate builds for native targets and for
//! `wasm32` like the other backends; only the desktop shell offers it. It
//! is a crate of its own rather than part of the core because it is a
//! backend (invariant 5: protocol knowledge stays in backend crates) and
//! because it brings a dependency the core does not need (`sha2`). See
//! "Calendar subscriptions (card l-01, D59)" in the architecture document.

pub mod address;
pub mod backend;
pub mod feed;
pub mod state;

pub use address::{Address, AddressError, is_subscription};
pub use backend::{CALENDAR_ID, Preview, Subscription, describe, preview};
pub use state::due;
