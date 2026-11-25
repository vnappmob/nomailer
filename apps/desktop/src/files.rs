//! File access for attachments: native dialogs and the file system. The core
//! and the UI never see paths (invariants 3 and 4); the shell reads and
//! writes the files and hands the core only bytes.

use std::path::Path;

use nomailer_core::attachment::{self, safe_file_name};

/// File types that a double click would run. "Open" refuses them; the user
/// can still save them and decide what to do.
const RUNNABLE: &[&str] = &[
    "app",
    "bat",
    "cmd",
    "com",
    "command",
    "csh",
    "exe",
    "jar",
    "js",
    "jse",
    "lnk",
    "msi",
    "pkg",
    "pl",
    "ps1",
    "py",
    "reg",
    "scr",
    "sh",
    "terminal",
    "vbs",
    "wsf",
    "dmg",
    "workflow",
    "action",
    "scpt",
    "scptd",
    "appex",
    "service",
    "dll",
    "cpl",
    "hta",
    // Documents that run code or a link when opened: web pages and
    // shortcuts, and Office files with macros.
    "html",
    "htm",
    "xhtml",
    "svg",
    "url",
    "webloc",
    "inetloc",
    "jnlp",
    "docm",
    "xlsm",
    "pptm",
    "iso",
    "wsh",
    "vbe",
    // Finder locations, installers and profiles, and saved web pages that
    // Safari opens from a `file:` address.
    "fileloc",
    "mpkg",
    "mobileconfig",
    "prefpane",
    "tool",
    "shortcut",
    "webarchive",
    "mht",
    "mhtml",
    "shtml",
    "xht",
    "xhtm",
    "osax",
    "kext",
    "plugin",
    "widget",
    "term",
    "applescript",
    "zsh",
    "bash",
    "ksh",
    "fish",
];

fn runnable(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RUNNABLE.iter().any(|r| r.eq_ignore_ascii_case(e)))
}

/// True for the image types the composer accepts when an image is pasted or
/// inserted. SVG is left out: it can carry script.
pub fn is_image_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|i| i.eq_ignore_ascii_case(e))
        })
}

/// Saves or opens attachment `index` of `raw`.
pub fn save_or_open(raw: &[u8], index: usize, open: bool) -> Result<Option<String>, String> {
    let (info, bytes) =
        attachment::extract(raw, index).ok_or("The attachment no longer exists.")?;
    save_or_open_bytes(&info.name, &bytes, open, &index.to_string())
}

/// Writes bytes that came from mail (an attachment, a message) to `path` and,
/// on macOS, marks the file with the quarantine attribute, as a browser does
/// for a download: Gatekeeper then checks an app or installer inside it, also
/// after Archive Utility extracts it, before it first runs. Every write of
/// mail content to a file the user can open goes through here.
pub fn write_untrusted(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)?;
    quarantine(path)
}

#[cfg(target_os = "macos")]
fn quarantine(path: &Path) -> std::io::Result<()> {
    // The attribute is "flags;hex time;agent;": 0x0081 is a download whose
    // origin has not been approved, as Apple's own agents write it.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    xattr::set(
        path,
        "com.apple.quarantine",
        format!("0081;{secs:x};nomailer;").as_bytes(),
    )
}

#[cfg(not(target_os = "macos"))]
fn quarantine(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Saves `bytes` as `name` where the user chooses, or with `open` writes
/// them to a private temporary folder (named after `tag`, which keeps two
/// files of the same name apart) and opens them with the system's default
/// application. Returns the file name used, or `None` when the user
/// cancelled the dialog.
pub fn save_or_open_bytes(
    name: &str,
    bytes: &[u8],
    open: bool,
    tag: &str,
) -> Result<Option<String>, String> {
    let name = safe_file_name(name);
    if open {
        if !cfg!(target_os = "macos") {
            return Err(
                "Opening attachments is not supported on this system yet; use Save.".into(),
            );
        }
        if runnable(&name) {
            return Err(
                "For safety, nomailer does not open programs or scripts. Use Save instead."
                    .to_owned(),
            );
        }
        let tag: String = tag
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let root = std::env::temp_dir().join("nomailer-attachments");
        sweep_opened(&root, std::time::SystemTime::now(), OPENED_KEPT_FOR);
        let dir = root.join(format!("{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot prepare the file: {e}"))?;
        let path = dir.join(&name);
        write_untrusted(&path, bytes).map_err(|e| format!("Cannot write the file: {e}"))?;
        open_with_system(&path)?;
        return Ok(Some(name));
    }
    let Some(path) = rfd::FileDialog::new().set_file_name(&name).save_file() else {
        return Ok(None);
    };
    write_untrusted(&path, bytes).map_err(|e| format!("Cannot save the file: {e}"))?;
    Ok(Some(
        path.file_name()
            .and_then(|n| n.to_str())
            .map_or(name, safe_file_name),
    ))
}

/// How long a file written for "Open" is kept. The application it was
/// handed to may still be reading it, so it is not removed at once; a day
/// later it is.
const OPENED_KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Removes the folders under `root` that "Open" wrote more than `kept_for`
/// before `now`. Failures are ignored: a file still in use stays for the
/// next sweep.
fn sweep_opened(root: &Path, now: std::time::SystemTime, kept_for: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > kept_for));
        if old {
            let path = entry.path();
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
}

/// Opens a file with the system's default application. Only macOS is
/// supported until the Windows and Linux shells are worked on (P3); a
/// file name passed through `cmd /C start` could be read as a command.
fn open_with_system(path: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Opening attachments is not supported on this system yet; use Save.".into());
    }
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Cannot open the file: {e}"))
}

/// One file the user picked to attach: a file name and its content.
pub struct Picked {
    pub name: String,
    pub data: Vec<u8>,
}

/// Lets the user pick files and reads them. `used` is how many bytes the
/// draft already carries and `limit` how many it may carry; a file that does
/// not fit is refused before it is read.
pub fn pick_files(used: usize, limit: usize) -> Result<Vec<Picked>, String> {
    let Some(paths) = rfd::FileDialog::new().pick_files() else {
        return Ok(Vec::new());
    };
    let mut picked = Vec::new();
    let mut left = limit.saturating_sub(used);
    let mut total = used;
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| "attachment".to_owned(), safe_file_name);
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("Cannot read {name}: {e}"))?
            .len();
        if usize::try_from(size).map_or(true, |s| s > left) {
            let would_be = usize::try_from(size)
                .unwrap_or(usize::MAX)
                .saturating_add(total);
            return Err(format!(
                "{}.",
                nomailer_core::queue::attachment_limit_message(&name, would_be, limit)
            ));
        }
        let data = std::fs::read(&path).map_err(|e| format!("Cannot read {name}: {e}"))?;
        left = left.saturating_sub(data.len());
        total = total.saturating_add(data.len());
        picked.push(Picked { name, data });
    }
    Ok(picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A handle to a directory that can change its times: Windows opens a
    /// directory only with backup semantics and write access to attributes.
    fn dir_handle(path: &std::path::Path) -> std::fs::File {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)
                .unwrap()
        }
        #[cfg(not(windows))]
        {
            std::fs::File::open(path).unwrap()
        }
    }

    #[test]
    fn files_written_for_open_are_removed_a_day_later() {
        let root = std::env::temp_dir().join(format!("nomailer-open-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("1-old");
        let fresh = root.join("2-fresh");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(old.join("a.pdf"), b"x").unwrap();
        std::fs::write(fresh.join("b.pdf"), b"x").unwrap();
        let now = std::time::SystemTime::now();
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        dir_handle(&old).set_modified(now - 2 * day).unwrap();
        sweep_opened(&root, now, day);
        assert!(!old.exists());
        assert!(fresh.join("b.pdf").exists());
        // A missing folder is not an error.
        sweep_opened(&root.join("none"), now, day);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn programs_and_scripts_are_not_opened() {
        for name in [
            "setup.EXE",
            "run.command",
            "x.app",
            "a.sh",
            "b.dmg",
            "page.HTML",
            "x.webloc",
            "m.docm",
            "a.fileloc",
            "page.webarchive",
            "Profile.mobileconfig",
            "x.mpkg",
            "a.pdf.FILELOC",
            "s.mhtml",
            "x.tool",
            "run.zsh",
        ] {
            assert!(runnable(name), "{name}");
        }
        for name in ["report.pdf", "photo.jpg", "notes.txt", "noext"] {
            assert!(!runnable(name), "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn files_from_mail_are_quarantined() {
        let dir = std::env::temp_dir().join(format!("nomailer-qtn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Invoice.zip");
        write_untrusted(&path, b"PK").unwrap();
        let value = xattr::get(&path, "com.apple.quarantine").unwrap().unwrap();
        let value = String::from_utf8(value).unwrap();
        assert!(value.starts_with("0081;"), "{value}");
        assert!(value.ends_with(";nomailer;"), "{value}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
