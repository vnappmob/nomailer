//! `css::sanitize_style_sheet_reporting`. The scoped result goes into a
//! `style` element, which is where the invariants read it. The first byte
//! picks the image mode.
#![no_main]

#[path = "../../crates/core/tests/support/invariants.rs"]
mod invariants;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, rest)) = data.split_first() else {
        return;
    };
    let allow_images = mode & 1 == 1;
    let css = String::from_utf8_lossy(rest);
    let (out, _, _) = nomailer_core::css::sanitize_style_sheet_reporting(&css, allow_images);
    let probe = format!("<style>{out}</style>");
    if let Err(violation) = invariants::check_fragment(&probe, allow_images) {
        panic!("css: {violation}");
    }
});
