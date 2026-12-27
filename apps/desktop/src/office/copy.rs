//! The copy of an attachment that a viewer window keeps while it is open.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The start of the name of every folder made here.
const PREFIX: &str = "nomailer-office-";
/// Held locked by the app that uses the folder. The system lets go of it when that app ends in
/// any way, so a lock that can be taken marks a folder left by a crash.
const LOCK: &str = "lock";
/// A folder without a lock file is being made right now, or was left half made.
const HALF_MADE: Duration = Duration::from_secs(60);

/// A copy that only this user can read, deleted when it is dropped.
pub struct Copy {
    dir: PathBuf,
    pub file: PathBuf,
    /// Closed before the folder is removed, which Windows asks for.
    lock: Option<File>,
}

impl Copy {
    /// `extension` is one of the shell's own, never text from the mail.
    pub fn new(extension: &str, bytes: &[u8]) -> io::Result<Copy> {
        Copy::new_in(&std::env::temp_dir(), extension, bytes)
    }

    fn new_in(root: &Path, extension: &str, bytes: &[u8]) -> io::Result<Copy> {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        let dir = root.join(format!("{PREFIX}{:016x}", u64::from_le_bytes(random)));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails when it exists: never a folder somebody else prepared.
        builder.create(&dir)?;
        let mut copy = Copy {
            file: dir.join(format!("file.{extension}")),
            dir,
            lock: None,
        };
        let lock = File::create_new(copy.dir.join(LOCK))?;
        lock.try_lock().map_err(io::Error::other)?;
        copy.lock = Some(lock);
        crate::files::write_untrusted(&copy.file, bytes)?;
        Ok(copy)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        drop(self.lock.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Removes the folders that an app which ended without closing its windows left behind.
pub fn sweep() {
    sweep_in(&std::env::temp_dir(), SystemTime::now());
}

fn sweep_in(root: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        // Not a link: `file_type` does not follow one.
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX)
            && entry.file_type().is_ok_and(|t| t.is_dir());
        if ours && is_left(&entry.path(), now) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn is_left(dir: &Path, now: SystemTime) -> bool {
    match File::open(dir.join(LOCK)) {
        // Let go again at the end of this line, before the folder is removed.
        Ok(lock) => lock.try_lock().is_ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::symlink_metadata(dir)
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > HALF_MADE)),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("office-copy-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_copy_goes_with_its_owner() {
        let root = root("drop");
        let copy = Copy::new_in(&root, "docx", b"text").unwrap();
        assert_eq!(std::fs::read(&copy.file).unwrap(), b"text");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&copy.dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(copy);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_sweep_takes_only_what_a_crash_left() {
        let root = root("sweep");
        let used = Copy::new_in(&root, "docx", b"text").unwrap();
        let mut left = Copy::new_in(&root, "xlsx", b"text").unwrap();
        // As when the app ended without dropping it.
        left.lock = None;
        let half = root.join(format!("{PREFIX}half"));
        std::fs::create_dir(&half).unwrap();
        let other = root.join("someone-elses");
        std::fs::create_dir(&other).unwrap();

        sweep_in(&root, SystemTime::now());
        assert!(used.file.exists() && !left.dir.exists() && half.exists());
        sweep_in(&root, SystemTime::now() + HALF_MADE * 2);
        assert!(used.file.exists() && !half.exists() && other.exists());
        drop(used);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
