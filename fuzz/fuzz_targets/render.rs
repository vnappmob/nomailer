//! `render_as` on raw message bytes, the whole path from MIME parsing to
//! the framed document. The first byte picks the image mode and
//! whether addresses in the text become links (card ux-140).
#![no_main]

#[path = "../../crates/core/tests/support/invariants.rs"]
mod invariants;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, raw)) = data.split_first() else {
        return;
    };
    let allow_images = mode & 1 == 1;
    let rendered = nomailer_core::message::render_as(
        raw,
        nomailer_core::message::RenderOptions {
            allow_images,
            text_links: mode & 2 == 2,
            ..Default::default()
        },
    );
    if let Some(doc) = rendered.html {
        if let Err(violation) = invariants::check_document(&doc, allow_images) {
            panic!("{violation}");
        }
    }
});
