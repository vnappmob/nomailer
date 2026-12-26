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

/// Like [`write_untrusted`], but fails with `AlreadyExists` instead of
/// replacing a file: the check and the creation are one step, so two writers
/// cannot pick the same name.
fn write_untrusted_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    drop(file);
    quarantine(path)
}

/// Names that Windows reserves for devices, with or without an extension.
fn is_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| {
            upper
                .strip_prefix(p)
                .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
        })
}

/// The file name to use for an attachment saved into a folder: the core's
/// safe name, with `_` in front of a name Windows reserves (on every system,
/// so that the folder can be copied to any other).
fn save_name(name: &str) -> String {
    let safe = safe_file_name(name);
    if is_reserved_name(&safe) {
        format!("_{safe}")
    } else {
        safe
    }
}

/// `name` with " (n)" before the extension: `report.pdf` becomes
/// `report (1).pdf`. `n` of 0 is the name itself.
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    match name.rfind('.').filter(|&dot| dot > 0) {
        Some(dot) => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        None => format!("{name} ({n})"),
    }
}

/// An attachment that [`save_all`] could not write.
#[derive(Debug, PartialEq, Eq)]
pub struct NotSaved {
    pub name: String,
    pub reason: String,
}

/// What [`save_all`] did.
#[derive(Debug, Default)]
pub struct SavedAll {
    /// The names the files were written under, in order.
    pub saved: Vec<String>,
    pub failed: Vec<NotSaved>,
}

/// How many " (n)" names are tried before a file is given up on.
const MAX_CLASHES: u32 = 999;

/// Writes the attachments `indexes` of `raw` into `dir`, never replacing a
/// file: a taken name gets " (1)", " (2)" and so on. One that cannot be
/// written does not stop the others. Repeated indexes are written once.
pub fn save_all(raw: &[u8], indexes: &[usize], dir: &Path) -> SavedAll {
    let mut done = SavedAll::default();
    let mut seen = Vec::new();
    for &index in indexes {
        if seen.contains(&index) {
            continue;
        }
        seen.push(index);
        let Some((info, bytes)) = attachment::extract(raw, index) else {
            done.failed.push(NotSaved {
                name: format!("attachment {}", index + 1),
                reason: "The attachment no longer exists.".into(),
            });
            continue;
        };
        let name = save_name(&info.name);
        match write_unique(dir, &name, &bytes) {
            Ok(used) => done.saved.push(used),
            Err(e) => done.failed.push(NotSaved {
                name,
                reason: format!("Cannot save the file: {e}"),
            }),
        }
    }
    done
}

fn write_unique(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<String> {
    for n in 0..=MAX_CLASHES {
        let candidate = numbered(name, n);
        match write_untrusted_new(&dir.join(&candidate), bytes) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many files with this name",
    ))
}

/// Asks for a folder and writes the attachments `indexes` of `raw` there.
/// Returns the folder's name and the outcome, or `None` when the user
/// cancelled the dialog. `raw` is read after the dialog, so a cancel costs
/// no download.
pub fn save_all_in_chosen_folder<E>(
    raw: impl FnOnce() -> Result<Vec<u8>, E>,
    indexes: &[usize],
) -> Result<Option<(String, SavedAll)>, E> {
    let Some(dir) = rfd::FileDialog::new().pick_folder() else {
        return Ok(None);
    };
    let raw = raw()?;
    let folder = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map_or_else(|| "the chosen folder".to_owned(), str::to_owned);
    Ok(Some((folder, save_all(&raw, indexes, &dir))))
}

/// The answer of "Open" when no application is registered for a file. The UI
/// knows it by its text (`NO_APP` in `ui/src/lib/officeFiles.ts`) and shows a
/// dialog with the other ways for an Office file (card ux-142).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const NO_APP: &str = "No app on this computer can open this file. Use Save instead.";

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
                "For safety, NoMailer does not open programs or scripts. Use Save instead."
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

/// Opens a file with the system's default application and brings that
/// application to the front. Only macOS is supported until the Windows and
/// Linux shells are worked on (P3).
///
/// On macOS this asks `NSWorkspace` instead of running `open` as a child
/// process (card ux-52): the request then comes from this application, which
/// is the active one, with `activates` set, and the application it returns is
/// asked to activate as well. See "Opening an attachment" in
/// `docs/02-architecture.md`.
#[cfg(target_os = "macos")]
// The Objective-C completion handler hands over raw pointers; the two
// dereferences below are the only unsafe code.
#[allow(unsafe_code)]
fn open_with_system(path: &Path) -> Result<(), String> {
    use block2::RcBlock;
    use objc2_app_kit::{
        NSApplicationActivationOptions, NSRunningApplication, NSWorkspace,
        NSWorkspaceOpenConfiguration,
    };
    use objc2_foundation::{NSError, NSString, NSURL};

    let Some(text) = path.to_str() else {
        return Err("Cannot open the file: its path is not valid text.".into());
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let workspace = NSWorkspace::sharedWorkspace();
    // For a file that is gone the system names no application either; opening
    // it says what is wrong.
    if path.exists() && workspace.URLForApplicationToOpenURL(&url).is_none() {
        return Err(NO_APP.into());
    }
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setActivates(true);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let handler = RcBlock::new(move |app: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: both pointers are either null or valid objects for the
        // duration of the call, as the completion handler's contract says.
        let result = if let Some(error) = unsafe { error.as_ref() } {
            Err(format!(
                "Cannot open the file: {}",
                error.localizedDescription()
            ))
        } else {
            if let Some(app) = unsafe { app.as_ref() } {
                app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
            }
            Ok(())
        };
        let _ = tx.send(result);
    });
    workspace.openURL_configuration_completionHandler(&url, &configuration, Some(&handler));
    // A slow launch is not a failure: the handler's answer only matters when
    // it is an error.
    rx.recv_timeout(OPEN_ANSWER_WAIT).unwrap_or(Ok(()))
}

#[cfg(not(target_os = "macos"))]
fn open_with_system(_path: &Path) -> Result<(), String> {
    Err("Opening attachments is not supported on this system yet; use Save.".into())
}

/// How long to wait for the system's answer to an open request.
#[cfg(target_os = "macos")]
const OPEN_ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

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

    /// A file that does not exist is refused by the system and the error
    /// reaches the caller; no application is started. Whether the opened
    /// application comes to the front is not testable without driving the
    /// screen (card ux-52).
    #[cfg(target_os = "macos")]
    #[test]
    fn opening_a_missing_file_reports_the_error() {
        let error = open_with_system(Path::new("/nonexistent-nomailer-dir/missing.txt"))
            .expect_err("a missing file cannot be opened");
        assert!(error.starts_with("Cannot open the file"), "{error}");
    }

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

    fn two_attachments(first: &str, second: &str) -> Vec<u8> {
        format!(
            "From: carol@example.org\r\nTo: alice@example.test\r\nSubject: Files\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
--m\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n\
--m\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"{first}\"\r\n\r\none\r\n\
--m\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"{second}\"\r\n\r\ntwo\r\n\
--m--\r\n"
        )
        .into_bytes()
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nomailer-saveall-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clashing_names_are_numbered_before_the_extension() {
        assert_eq!(numbered("report.pdf", 0), "report.pdf");
        assert_eq!(numbered("report.pdf", 1), "report (1).pdf");
        assert_eq!(numbered("archive.tar.gz", 2), "archive.tar (2).gz");
        assert_eq!(numbered("README", 3), "README (3)");
        assert_eq!(numbered(".profile", 1), ".profile (1)");
    }

    #[test]
    fn windows_device_names_get_a_prefix() {
        for name in ["CON", "con.txt", "Nul.tar.gz", "COM1", "lpt9.doc", "AUX "] {
            assert!(is_reserved_name(name), "{name}");
            assert!(save_name(name).starts_with('_'), "{name}");
        }
        for name in ["COM0", "COM10.txt", "console.txt", "report.pdf", "xcon"] {
            assert!(!is_reserved_name(name), "{name}");
        }
    }

    #[test]
    fn save_names_have_no_path_parts() {
        for name in ["../../etc/passwd", "..\\..\\boot.ini", "a\u{0}b.txt", ".."] {
            let safe = save_name(name);
            assert!(!safe.contains(['/', '\\', '\0']), "{safe}");
            assert!(safe != ".." && safe != ".", "{safe}");
        }
    }

    #[test]
    fn save_all_numbers_clashes_and_never_overwrites() {
        let dir = temp_dir("clash");
        std::fs::write(dir.join("a.txt"), b"mine").unwrap();
        let raw = two_attachments("a.txt", "a.txt");
        let done = save_all(&raw, &[0, 1], &dir);
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        assert_eq!(done.saved, ["a (1).txt", "a (2).txt"]);
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"mine");
        assert_eq!(std::fs::read(dir.join("a (1).txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.join("a (2).txt")).unwrap(), b"two");
        // A second run adds more copies instead of replacing any.
        let again = save_all(&raw, &[0], &dir);
        assert_eq!(again.saved, ["a (3).txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_all_stays_in_the_folder_and_reports_missing_parts() {
        let dir = temp_dir("sanitize");
        let raw = two_attachments("../../escape.txt", "CON.txt");
        let done = save_all(&raw, &[0, 0, 1, 7], &dir);
        assert_eq!(done.saved, ["escape.txt", "_CON.txt"]);
        assert_eq!(done.failed.len(), 1);
        assert_eq!(done.failed[0].name, "attachment 8");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert!(!dir.parent().unwrap().join("escape.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_all_reports_a_folder_that_cannot_be_written() {
        let dir = temp_dir("missing");
        std::fs::remove_dir_all(&dir).unwrap();
        let done = save_all(&two_attachments("a.txt", "b.txt"), &[0, 1], &dir);
        assert!(done.saved.is_empty());
        assert_eq!(done.failed.len(), 2);
        assert!(done.failed[0].reason.starts_with("Cannot save the file"));
    }
}
