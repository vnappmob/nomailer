//! Hands an address to the system's handler (the browser or the mail
//! program). The only place that does; `native::open_outside` decides what
//! may reach it. A module of its own so that the Windows shell checks can
//! record addresses instead of starting a browser.
//!
//! On Windows the address goes to `ShellExecuteExW` (card sec-06), not to
//! `explorer.exe`, which parses its command line in its own way. The handler
//! receives the address by text substitution into its registered command
//! line (`"%1"`), so only the characters of a URL are passed on, everything
//! else percent-encoded.

// Calling the Windows shell is `unsafe` in the bindings; the workspace denies
// `unsafe_code`, so it is allowed here, with the reason at each use.
#![cfg_attr(target_os = "windows", allow(unsafe_code))]

use std::io;

/// Opens `address` with the system's handler.
#[cfg(not(target_os = "windows"))]
pub fn launch(address: &str) -> io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(address)
        .spawn()
        .map(|_| ())
}

/// How long a caller that wants to know of a failure waits for the launcher.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Runs `open` on a thread of its own, which logs a failure. The result
/// arrives on the receiver; dropping it leaves the launcher to finish alone.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn on_a_thread(
    open: impl FnOnce() -> io::Result<()> + Send + 'static,
) -> io::Result<std::sync::mpsc::Receiver<io::Result<()>>> {
    let (done, result) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("open-outside".into())
        .spawn(move || {
            let outcome = open();
            if let Err(error) = &outcome {
                crate::logging::warn("app", &format!("the shell could not open a link: {error}"));
            }
            let _ = done.send(outcome);
        })?;
    Ok(result)
}

/// Starts `open` and does not wait for it: the thread of the windows must
/// not wait for a slow handler.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn start(open: impl FnOnce() -> io::Result<()> + Send + 'static) -> io::Result<()> {
    on_a_thread(open).map(drop)
}

/// The longest address handed to Windows, in bytes: a command line holds at
/// most 32,767 characters, the handler's own path included.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const WINDOWS_LIMIT: usize = 32_000;

/// The form of `address` that may reach the Windows shell, or `None`: an
/// `http:`, `https:` or `mailto:` address (so never a path, a program or
/// another scheme) of the characters a URL is written with. Spaces, quotes,
/// backslashes and the like are percent-encoded, so the address cannot end
/// the quoted argument of the handler's command line.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub fn windows_address(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once(':')?;
    let allowed = ["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    if !allowed || rest.is_empty() || address.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::with_capacity(address.len());
    for byte in address.bytes() {
        // RFC 3986: unreserved, reserved, and `%` of an existing escape.
        if byte.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    (out.len() <= WINDOWS_LIMIT).then_some(out)
}

/// Opens `address` with the system's handler.
///
/// The call is made on a thread of its own, with the single-threaded
/// apartment some shell extensions need; this waits a little for its result,
/// so that a failure can be shown to the user. Not for the thread of the
/// windows.
#[cfg(target_os = "windows")]
pub fn launch(address: &str) -> io::Result<()> {
    let address = allowed(address)?;
    // Still running after this long (a handler is starting, or Windows asks
    // which one to use): not a failure.
    on_a_thread(move || shell_execute(&address))?
        .recv_timeout(ANSWER_WAIT)
        .unwrap_or(Ok(()))
}

/// The same without waiting: a failure is only logged.
#[cfg(target_os = "windows")]
pub fn launch_detached(address: &str) -> io::Result<()> {
    let address = allowed(address)?;
    start(move || shell_execute(&address))
}

/// `open` and `xdg-open` are started, not waited for, as above.
#[cfg(not(target_os = "windows"))]
pub fn launch_detached(address: &str) -> io::Result<()> {
    launch(address)
}

#[cfg(target_os = "windows")]
fn allowed(address: &str) -> io::Result<String> {
    windows_address(address)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "address not allowed"))
}

#[cfg(target_os = "windows")]
fn shell_execute(address: &str) -> io::Result<()> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let file = HSTRING::from(address);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(std::mem::size_of::<SHELLEXECUTEINFOW>()).unwrap_or_default(),
        // This thread ends right after the call, so the shell must finish
        // the launch before returning.
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: COM is initialised and uninitialised on this thread alone;
    // `info` is fully initialised, its size is set, and `file` and the verb
    // outlive the call, which does not keep the pointers.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let outcome = ShellExecuteExW(&raw mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        outcome.map_err(io::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_launcher_does_not_hold_the_call() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let started = std::time::Instant::now();
        start(move || {
            let _ = held.recv_timeout(std::time::Duration::from_secs(10));
            Ok(())
        })
        .unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "the call waited {:?}",
            started.elapsed()
        );
        drop(release);
    }

    #[test]
    fn web_and_mail_addresses_pass_unchanged() {
        for address in [
            "https://example.test/a,b?q=1&r=a%20b#c",
            "http://user@example.test:8080/",
            "HTTPS://example.test/",
            "mailto:a@example.test?subject=Hi%20there&body=one,two",
        ] {
            assert_eq!(windows_address(address).as_deref(), Some(address));
        }
    }

    #[test]
    fn nothing_but_web_and_mail_reaches_the_shell() {
        for address in [
            "file:///C:/Windows/System32/calc.exe",
            r"C:\Windows\System32\calc.exe",
            r"\\server.example.test\share\x.exe",
            "calc.exe",
            "/select,C:\\Windows",
            "ms-settings:display",
            "search-ms:query=x",
            "javascript:alert(1)",
            "shell:startup",
            " https://example.test/",
            "https:",
            "https://example.test/\r\n",
            "https://example.test/\0x",
        ] {
            assert_eq!(windows_address(address), None, "{address:?}");
        }
        let long = format!("https://example.test/{}", "a".repeat(WINDOWS_LIMIT));
        assert_eq!(windows_address(&long), None);
    }

    #[test]
    fn what_could_end_an_argument_is_encoded() {
        assert_eq!(
            windows_address("mailto:a\" --flag \"b@example.test").as_deref(),
            Some("mailto:a%22%20--flag%20%22b@example.test")
        );
        assert_eq!(
            windows_address("https://example.test/?,/select,C:\\x|y^{z}<é>").as_deref(),
            Some("https://example.test/?,/select,C:%5Cx%7Cy%5E%7Bz%7D%3C%C3%A9%3E")
        );
    }
}
