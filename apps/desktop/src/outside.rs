//! Hands an address to the system's handler (the browser or the mail
//! program). The only place that does; `native::open_outside` decides what
//! may reach it. A module of its own so that the Windows shell checks can
//! record addresses instead of starting a browser.

/// Opens `address` with the system's handler.
pub fn launch(address: &str) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(address)
        .spawn()
        .map(|_| ())
}
