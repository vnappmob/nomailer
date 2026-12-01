//! Relaunch after an installed update on macOS (card rel-04).
//!
//! Tauri's own restart runs `open -n -g <bundle>` while the old process is
//! still alive and exits right after, so LaunchServices starts a second
//! instance of the app next to the one that is quitting. After an in-app
//! update this left a second nomailer icon in the Dock instead of reusing the
//! one the user keeps there. The relaunch here does what Sparkle does instead:
//! a small detached helper waits until this process has exited and only then
//! opens the bundle, without `-n` (no second instance is asked for) and
//! without `-g` (the app comes to the front like any normal launch). See
//! "Updates" in `docs/02-architecture.md`.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path};
use std::process::{Command, Stdio};

/// The helper: waits while the process `$1` exists, at most `$2` checks a
/// tenth of a second apart, then replaces itself with `$3` and the remaining
/// arguments. `kill -0` only asks whether the process exists. The old app's
/// parent is launchd (or the shell that started a development build), which
/// reaps it as soon as it exits, so the check does not see a zombie.
const WAIT_THEN_OPEN: &str = r#"pid="$1"; limit="$2"; shift 2
n=0
while kill -0 "$pid" 2>/dev/null; do
  n=$((n + 1))
  [ "$n" -ge "$limit" ] && break
  sleep 0.1
done
exec "$@""#;

/// Checks before the helper opens the app anyway: 30 seconds. Quitting
/// normally takes well under a second; if this process is still there then,
/// `open` brings it to the front instead of leaving the user with nothing.
const WAIT_CHECKS: u32 = 300;

const OPEN: &str = "/usr/bin/open";

/// The `.app` directory around an executable at `<bundle>/Contents/MacOS/<exe>`,
/// the layout Tauri's restart also expects; `None` for a binary outside a
/// bundle, such as a development build run from the target directory.
pub fn bundle_root(exe: &Path) -> Option<&Path> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let named = |dir: &Path, name: &str| {
        dir.components().next_back() == Some(Component::Normal(OsStr::new(name)))
    };
    if !named(macos, "MacOS") || !named(contents, "Contents") {
        return None;
    }
    let bundle = contents.parent()?;
    bundle
        .extension()
        .is_some_and(|e| e == "app")
        .then_some(bundle)
}

/// The arguments of `open`: the data directory of this run is passed on, so
/// a run with `NOMAILER_DATA_DIR` comes back with the same data; `open`
/// starts the app through LaunchServices, which does not inherit this
/// process's environment.
fn open_args(bundle: &Path, data_dir: Option<&OsStr>) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(dir) = data_dir.filter(|d| !d.is_empty()) {
        let mut env = OsString::from(crate::config::DATA_DIR_VAR);
        env.push("=");
        env.push(dir);
        args.push(OsString::from("--env"));
        args.push(env);
    }
    args.push(bundle.as_os_str().to_owned());
    args
}

/// The helper as a command: `sh` runs the wait, then `opener` with `args`.
/// It gets no standard input or output and a process group of its own, so it
/// neither holds on to this process's terminal nor goes when this process
/// does.
fn helper(pid: u32, checks: u32, opener: &OsStr, args: &[OsString]) -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(WAIT_THEN_OPEN)
        .arg("nomailer-relaunch")
        .arg(pid.to_string())
        .arg(checks.to_string())
        .arg(opener)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    command
}

/// The command that reopens `bundle` once the process `pid` has exited.
pub fn relauncher(pid: u32, bundle: &Path, data_dir: Option<&OsStr>) -> Command {
    helper(
        pid,
        WAIT_CHECKS,
        OsStr::new(OPEN),
        &open_args(bundle, data_dir),
    )
}

/// Starts the helper for this process and the bundle `exe` lives in. The
/// caller then quits the app; on an error it should fall back to Tauri's
/// restart.
pub fn spawn_for(exe: &Path) -> Result<(), String> {
    let bundle =
        bundle_root(exe).ok_or_else(|| "the app is not running from an app bundle".to_owned())?;
    let data_dir = std::env::var_os(crate::config::DATA_DIR_VAR);
    relauncher(std::process::id(), bundle, data_dir.as_deref())
        .spawn()
        .map(drop)
        .map_err(|e| format!("the relaunch helper could not start: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    #[test]
    fn the_bundle_is_found_around_the_executable() {
        let exe = Path::new("/Applications/nomailer.app/Contents/MacOS/nomailer-desktop");
        assert_eq!(
            bundle_root(exe),
            Some(Path::new("/Applications/nomailer.app"))
        );
        let spaced = Path::new("/Users/x/My Apps/nomailer.app/Contents/MacOS/nomailer");
        assert_eq!(
            bundle_root(spaced),
            Some(Path::new("/Users/x/My Apps/nomailer.app"))
        );
    }

    #[test]
    fn a_binary_outside_a_bundle_has_none() {
        for exe in [
            "/tmp/target/debug/nomailer-desktop",
            "/x/Contents/MacOS/nomailer-desktop",
            "/x/nomailer.app/Contents/Resources/nomailer-desktop",
            "/x/nomailer.app/Other/MacOS/nomailer-desktop",
            "nomailer-desktop",
        ] {
            assert_eq!(bundle_root(Path::new(exe)), None, "{exe}");
        }
    }

    #[test]
    fn the_relauncher_opens_the_bundle_without_a_new_instance_or_background() {
        let bundle = Path::new("/Applications/nomailer.app");
        let command = relauncher(4242, bundle, None);
        assert_eq!(command.get_program(), "/bin/sh");
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(args[0], "-c");
        assert_eq!(args[1], WAIT_THEN_OPEN);
        assert_eq!(
            &args[2..],
            [
                "nomailer-relaunch",
                "4242",
                "300",
                OPEN,
                "/Applications/nomailer.app"
            ]
            .map(OsStr::new)
        );
        assert!(!args.iter().any(|a| *a == "-n" || *a == "-g"));
    }

    #[test]
    fn the_data_directory_of_the_run_is_passed_on() {
        let bundle = Path::new("/tmp/x/nomailer.app");
        let args = open_args(bundle, Some(OsStr::new("/tmp/data dir")));
        assert_eq!(
            args,
            [
                "--env",
                "NOMAILER_DATA_DIR=/tmp/data dir",
                "/tmp/x/nomailer.app"
            ]
            .map(OsString::from)
        );
        assert_eq!(
            open_args(bundle, Some(OsStr::new(""))),
            [OsString::from("/tmp/x/nomailer.app")]
        );
    }

    #[test]
    fn spawning_outside_a_bundle_fails_so_the_caller_falls_back() {
        assert!(spawn_for(Path::new("/tmp/target/debug/nomailer-desktop")).is_err());
    }

    /// A fresh directory for one test's marker file.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nomailer-relaunch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The real helper script, with `touch` in place of `open`: nothing runs
    /// while the watched process lives, the opener runs once it has exited.
    #[test]
    fn the_helper_waits_for_the_process_to_exit() {
        let dir = scratch("wait");
        let marker = dir.join("opened");
        let mut watched = Command::new("/bin/sleep").arg("1").spawn().unwrap();
        let started = Instant::now();
        let mut relauncher = helper(
            watched.id(),
            WAIT_CHECKS,
            OsStr::new("/usr/bin/touch"),
            &[marker.clone().into()],
        )
        .spawn()
        .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert!(!marker.exists(), "opened while the process was alive");
        // Reaped here as launchd reaps the app, so `kill -0` stops seeing it.
        watched.wait().unwrap();
        assert!(relauncher.wait().unwrap().success());
        assert!(marker.exists());
        assert!(started.elapsed() >= Duration::from_millis(900));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_helper_opens_anyway_after_its_time_limit() {
        let dir = scratch("limit");
        let marker = dir.join("opened");
        let mut watched = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut relauncher = helper(
            watched.id(),
            3,
            OsStr::new("/usr/bin/touch"),
            &[marker.clone().into()],
        )
        .spawn()
        .unwrap();
        let finished = relauncher.wait().is_ok_and(|s| s.success());
        let opened = finished && marker.exists();
        let _ = watched.kill();
        let _ = watched.wait();
        let _ = std::fs::remove_dir_all(dir);
        assert!(opened);
    }

    /// Manual check against two local bundles (card rel-04); see the notes
    /// of that card. `NOMAILER_RELAUNCH_TEST_PID` is the running old app,
    /// `NOMAILER_RELAUNCH_TEST_EXE` the executable inside the bundle that
    /// replaced it. Starts the helper exactly as the app does; the caller then
    /// quits the old app and checks what runs.
    #[test]
    #[ignore = "needs a running app bundle, see the doc comment"]
    // The helper must outlive this test, as it outlives the app; launchd
    // reaps it.
    #[allow(clippy::zombie_processes)]
    fn relaunch_a_local_bundle() {
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n} is not set"));
        let pid: u32 = var("NOMAILER_RELAUNCH_TEST_PID").parse().unwrap();
        let exe = PathBuf::from(var("NOMAILER_RELAUNCH_TEST_EXE"));
        let bundle = bundle_root(&exe).unwrap();
        let data_dir = std::env::var_os(crate::config::DATA_DIR_VAR);
        relauncher(pid, bundle, data_dir.as_deref())
            .spawn()
            .unwrap();
    }
}
