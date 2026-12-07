//! `sanitize_html_with` and the checks around it. The first byte picks the
//! image mode (low bit) so one corpus covers both; the rest is the markup.
#![no_main]

#[path = "../../crates/core/tests/support/invariants.rs"]
mod invariants;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, rest)) = data.split_first() else {
        return;
    };
    let html = String::from_utf8_lossy(rest);
    if let Err(violation) = invariants::check_sanitize(&html, mode & 1 == 1) {
        panic!("{violation}");
    }
});
