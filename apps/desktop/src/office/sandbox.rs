//! What a reader process may reach: its own file and nothing else.
//!
//! The reader is the app's own program with the user's rights, so a fault in it that a file can use
//! would otherwise reach whatever the user can. On macOS it enters a sandbox before it opens the
//! file, and cannot leave it: it reads that one file, writes nothing, has no network, starts no
//! program and talks to no service of the system, the Keychain among them.
//!
//! Windows and Linux have none yet ("Office files" in `docs/02-architecture.md`).

use std::io;
use std::path::{Path, PathBuf};

/// Folders of fonts the reader may read as well. None while it draws with the fonts it brings.
#[cfg(target_os = "macos")]
const FONTS: [&str; 0] = [];

/// Closes every file and connection that came with the process, but for its input and output. Called
/// first of all, before the process opens anything of its own.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn let_go() {
    // The list is a file of its own while it is read, so it is read to its end first.
    let open: Vec<i32> = std::fs::read_dir("/dev/fd")
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    for file in open {
        if file > 2 {
            // SAFETY: nothing of this process has opened a file yet, so no one uses the number. One
            // that is closed already, as that of the list is, only gives an error.
            unsafe { libc::close(file) };
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn let_go() {}

/// Whether the process has a file or a connection of this number.
#[cfg(all(debug_assertions, target_os = "macos"))]
#[allow(unsafe_code)]
pub fn holds(file: i32) -> bool {
    // SAFETY: it only asks for the flags of a number, which may be of no file.
    unsafe { libc::fcntl(file, libc::F_GETFD) != -1 }
}

/// Only macOS shuts the reader in.
#[cfg(all(debug_assertions, not(target_os = "macos")))]
pub fn holds(_: i32) -> bool {
    true
}

/// Shuts the process in with `file` and gives the path to open it by. On an error nothing of the
/// file may be read.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn enter(file: &Path) -> io::Result<PathBuf> {
    use std::ffi::{CString, c_char, c_int};

    unsafe extern "C" {
        // In libSystem. The header calls it deprecated in favour of the App Sandbox, which is for
        // a whole app and not for one of its processes; browsers use it the same way.
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }

    // The rules are about real paths, and the folder of temporary files is behind a link.
    let file = file.canonicalize()?;
    let profile = CString::new(rules(&file)?)?;
    let mut error = std::ptr::null_mut();
    // SAFETY: `profile` ends with a zero and lives for the call. With 0 for the flags it is read
    // as rules, not as a name. `error` is null or a string that is freed once, below.
    let entered = unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) };
    if !error.is_null() {
        // SAFETY: it came from the call above and is not used after this.
        unsafe { sandbox_free_error(error) };
    }
    if entered == 0 {
        Ok(file)
    } else {
        Err(io::Error::other("the reader could not be shut in"))
    }
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps)]
pub fn enter(file: &Path) -> io::Result<PathBuf> {
    Ok(file.to_owned())
}

#[cfg(target_os = "macos")]
fn rules(file: &Path) -> io::Result<String> {
    let mut rules = format!(
        "(version 1)(deny default)(allow sysctl-read)(allow file-read* (literal {}))",
        quoted(file)?
    );
    for folder in FONTS {
        rules += &format!(
            "(allow file-read* (subpath {}))",
            quoted(Path::new(folder))?
        );
    }
    Ok(rules)
}

#[cfg(target_os = "macos")]
fn quoted(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .filter(|p| !p.contains(char::is_control))
        .ok_or_else(|| io::Error::other("a path that cannot be written as a rule"))?;
    Ok(format!(
        "\"{}\"",
        path.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_path_adds_no_rule() {
        let rules = rules(Path::new("/a\") (allow default) (\\")).unwrap();
        assert!(rules.ends_with(r#"(literal "/a\") (allow default) (\\"))"#));
        assert!(quoted(Path::new("/a\n")).is_err());
    }
}
