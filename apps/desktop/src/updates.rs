//! Automatic updates (card p2-06).
//!
//! The Tauri updater plugin does the work: it fetches a manifest, downloads
//! the archive of the new app bundle, verifies its minisign signature against
//! the public key compiled into this build, and replaces the bundle. This
//! module decides which manifest to ask for and exposes a check and an
//! install command to the About page of Settings.
//!
//! Releases are GitHub Releases (D54): the manifest address and the public
//! key are in `tauri.conf.json` (`plugins.updater`), and the manifest is the
//! `latest.json` of the latest published release, so only the stable channel
//! exists. A build can replace both at compile time (`NOMAILER_UPDATE_URL`,
//! with `{channel}` where the channel name goes, and `NOMAILER_UPDATER_PUBKEY`,
//! the content of the `.pub` file made by `tauri signer generate`); such a
//! build offers the beta channel too. A build without an address or a key
//! reports that updates are not set up and never goes online. Nothing here
//! runs without the user pressing a button.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, State, Url, Wry};
use tauri_plugin_updater::{Config, Update, UpdaterExt};

use crate::logging;
use crate::mail::App;

type AppState<'a> = State<'a, std::sync::Arc<App>>;

/// Endpoint template that replaces the configured address, fixed at build
/// time; `{channel}` is replaced by the channel name.
const URL_TEMPLATE: Option<&str> = option_env!("NOMAILER_UPDATE_URL");

/// Public key that replaces the configured one, fixed at build time.
const PUBKEY: Option<&str> = option_env!("NOMAILER_UPDATER_PUBKEY");

/// Event with the download progress while an update installs.
const PROGRESS: &str = "update-progress";

/// Which stream of releases the app follows (Settings, About).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Releases that are considered ready for everyone. The default.
    #[default]
    Stable,
    /// Earlier builds of the next release, for people who want to try them.
    Beta,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "stable" => Some(Self::Stable),
            "beta" => Some(Self::Beta),
            _ => None,
        }
    }
}

fn template() -> Option<&'static str> {
    URL_TEMPLATE.map(str::trim).filter(|t| !t.is_empty())
}

/// The channels a build offers: both with an address template, otherwise
/// stable only, because GitHub's "latest release" never names a pre-release.
fn channels(template: Option<&str>) -> &'static [Channel] {
    if template.is_some() {
        &[Channel::Stable, Channel::Beta]
    } else {
        &[Channel::Stable]
    }
}

/// The manifest address for a channel: `Ok(None)` means the address in
/// `tauri.conf.json`, which serves the stable channel.
fn endpoint(template: Option<&str>, channel: Channel) -> Result<Option<Url>, String> {
    match template {
        Some(t) => t
            .replace("{channel}", channel.name())
            .parse()
            .map(Some)
            .map_err(|_| "The update address of this build is not a valid URL.".to_owned()),
        None if channel == Channel::Stable => Ok(None),
        None => Err("Beta builds are not offered yet.".to_owned()),
    }
}

/// The address with a `t=<unix seconds>` query parameter, so that no cache
/// between the app and GitHub can answer a check with an older manifest. An
/// existing `t` parameter is replaced.
fn with_cache_buster(mut url: Url, unix_seconds: u64) -> Url {
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != "t")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        query.extend_pairs(kept);
        query.append_pair("t", &unix_seconds.to_string());
    }
    url
}

/// The addresses configured in `tauri.conf.json` (`plugins.updater.endpoints`).
fn configured_endpoints(handle: &AppHandle) -> Vec<Url> {
    handle
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("endpoints"))
        .and_then(|e| e.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter_map(|s| s.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn pubkey() -> Option<&'static str> {
    PUBKEY.map(str::trim).filter(|k| !k.is_empty())
}

/// A non-empty value of the updater section of `tauri.conf.json`.
fn configured_value(handle: &AppHandle, key: &str) -> bool {
    handle
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get(key))
        .is_some_and(|v| match v {
            serde_json::Value::String(s) => !s.trim().is_empty(),
            serde_json::Value::Array(a) => !a.is_empty(),
            _ => false,
        })
}

/// The updater plugin. A key fixed at build time replaces the configured
/// one; without either the plugin is still registered (the app state must
/// exist) but every check stops before going online, see `check_for_update`.
pub fn plugin() -> TauriPlugin<Wry, Config> {
    let builder = tauri_plugin_updater::Builder::new();
    match pubkey() {
        Some(key) => builder.pubkey(key),
        None => builder,
    }
    .build()
}

/// The update found by the last check, kept for the install step.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    /// Version of this build.
    version: String,
    channel: &'static str,
    /// The channels this build can follow; the page offers a choice only when
    /// there is more than one.
    channels: Vec<&'static str>,
    /// False when the build has no update address or key; the page then says
    /// so instead of offering a check.
    configured: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOffer {
    version: String,
    notes: Option<String>,
    /// Release date, RFC 3339.
    date: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

/// Why this build cannot check for updates, if it cannot.
fn not_configured(handle: &AppHandle) -> Option<String> {
    if template().is_none() && !configured_value(handle, "endpoints") {
        Some(
            "Updates are not set up in this build: it was compiled without an update address."
                .to_owned(),
        )
    } else if pubkey().is_none() && !configured_value(handle, "pubkey") {
        Some(
            "Updates are not set up in this build: it was compiled without a signing key."
                .to_owned(),
        )
    } else {
        None
    }
}

/// The saved channel, or stable when this build does not offer it.
fn effective_channel(saved: Channel) -> Channel {
    if channels(template()).contains(&saved) {
        saved
    } else {
        Channel::Stable
    }
}

#[tauri::command]
pub fn get_update_state(handle: AppHandle, app: AppState<'_>) -> UpdateState {
    UpdateState {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        channel: effective_channel(app.settings.get().update_channel).name(),
        channels: channels(template()).iter().map(|c| c.name()).collect(),
        configured: not_configured(&handle).is_none(),
    }
}

#[tauri::command]
pub fn set_update_channel(
    app: AppState<'_>,
    pending: State<'_, Pending>,
    channel: String,
) -> Result<(), String> {
    let channel = Channel::parse(&channel).ok_or("That update channel does not exist.")?;
    if !channels(template()).contains(&channel) {
        return Err(format!(
            "The {} channel is not offered by this build.",
            channel.name()
        ));
    }
    app.settings.update(|s| s.update_channel = channel)?;
    // An offer from the other channel must not be installed by mistake.
    if let Ok(mut slot) = pending.0.lock() {
        *slot = None;
    }
    Ok(())
}

/// Asks the update server of the chosen channel whether a newer version
/// exists. `None` means this build is up to date.
#[tauri::command]
pub async fn check_for_update(
    handle: AppHandle,
    app: AppState<'_>,
    pending: State<'_, Pending>,
) -> Result<Option<UpdateOffer>, String> {
    if let Some(reason) = not_configured(&handle) {
        return Err(reason);
    }
    let channel = effective_channel(app.settings.get().update_channel);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let urls = match endpoint(template(), channel)? {
        Some(url) => vec![url],
        None => configured_endpoints(&handle),
    };
    // Every check asks for a fresh manifest: GitHub's "latest" address is
    // redirected and cached, and a stale answer hides a new release for hours.
    let mut builder = handle
        .updater_builder()
        .header("Cache-Control", "no-cache")
        .and_then(|b| b.header("Pragma", "no-cache"))
        .map_err(|e| failure("prepare", &e))?;
    if !urls.is_empty() {
        builder = builder
            .endpoints(
                urls.into_iter()
                    .map(|u| with_cache_buster(u, now))
                    .collect(),
            )
            .map_err(|e| failure("prepare", &e))?;
    }
    let updater = builder.build().map_err(|e| failure("prepare", &e))?;
    let found = updater.check().await.map_err(|e| failure("check", &e))?;
    let offer = found.as_ref().map(|u| UpdateOffer {
        version: u.version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    logging::info(
        "updates",
        &match &offer {
            Some(o) => format!(
                "update {} found on the {} channel",
                o.version,
                channel.name()
            ),
            None => format!("up to date on the {} channel", channel.name()),
        },
    );
    *pending
        .0
        .lock()
        .map_err(|_| "The update could not be kept.")? = found;
    Ok(offer)
}

/// Downloads the update found by the last check, verifies its signature,
/// replaces the app and starts the new version.
#[tauri::command]
pub async fn install_update(handle: AppHandle, pending: State<'_, Pending>) -> Result<(), String> {
    let update = pending
        .0
        .lock()
        .map_err(|_| "The update could not be kept.")?
        .take()
        .ok_or("There is no update to install. Check for updates first.")?;
    let mut downloaded: u64 = 0;
    let progress = handle.clone();
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress.emit(PROGRESS, Progress { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(|e| failure("install", &e))?;
    logging::info("updates", &format!("update {} installed", update.version));
    relaunch(&handle)
}

/// Starts the installed version. On macOS a helper opens the bundle once this
/// process has exited, and the app quits normally (card rel-04, see
/// `relaunch`); if the helper cannot start, and on other systems, Tauri's
/// restart does it.
fn relaunch(handle: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let started = tauri::process::current_binary(&handle.env())
            .map_err(|e| format!("the app's path is unknown: {e}"))
            .and_then(|exe| crate::relaunch::spawn_for(&exe));
        match started {
            Ok(()) => {
                logging::info("updates", "relaunching once this process has exited");
                handle.exit(0);
                return Ok(());
            }
            Err(e) => logging::warn("updates", &format!("{e}; restarting directly")),
        }
    }
    handle.restart()
}

/// Logs the technical error and returns a message for the user.
fn failure(step: &str, error: &tauri_plugin_updater::Error) -> String {
    logging::warn("updates", &format!("update {step} failed: {error}"));
    use tauri_plugin_updater::Error as E;
    match error {
        E::Reqwest(_) | E::Network(_) => {
            "The update server could not be reached. Check your connection and try again."
                .to_owned()
        }
        E::Minisign(_) | E::Base64(_) | E::SignatureUtf8(_) => {
            "The downloaded update failed its signature check and was not installed.".to_owned()
        }
        other => format!("The update could not be completed ({other})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_have_stable_names() {
        assert_eq!(Channel::default(), Channel::Stable);
        assert_eq!(Channel::parse("beta"), Some(Channel::Beta));
        assert_eq!(Channel::parse("Beta"), None);
        assert_eq!(Channel::Beta.name(), "beta");
    }

    #[test]
    fn the_channel_fills_the_endpoint_template() {
        let t = Some("https://updates.example.test/{channel}/latest.json");
        assert_eq!(
            endpoint(t, Channel::Beta).unwrap().unwrap().as_str(),
            "https://updates.example.test/beta/latest.json"
        );
        assert_eq!(
            endpoint(t, Channel::Stable).unwrap().unwrap().path(),
            "/stable/latest.json"
        );
        assert!(endpoint(Some("not a url"), Channel::Stable).is_err());
        assert_eq!(channels(t), &[Channel::Stable, Channel::Beta]);
    }

    #[test]
    fn without_a_template_stable_uses_the_configured_address_and_beta_is_not_offered() {
        assert_eq!(endpoint(None, Channel::Stable), Ok(None));
        assert!(endpoint(None, Channel::Beta).is_err());
        assert_eq!(channels(None), &[Channel::Stable]);
    }

    #[test]
    fn the_cache_buster_adds_or_replaces_the_t_parameter() {
        let plain: Url = "https://example.test/latest.json".parse().unwrap();
        assert_eq!(
            with_cache_buster(plain, 42).as_str(),
            "https://example.test/latest.json?t=42"
        );
        let other: Url = "https://example.test/x.json?a=1&t=7".parse().unwrap();
        assert_eq!(
            with_cache_buster(other, 43).as_str(),
            "https://example.test/x.json?a=1&t=43"
        );
    }

    /// The release manifest is the `latest.json` of GitHub's latest published
    /// release (D54), signed with the key in the same file.
    #[test]
    fn the_configuration_points_at_the_release_manifest() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(
            updater["endpoints"],
            serde_json::json!([
                "https://github.com/vnappmob/nomailer/releases/latest/download/latest.json"
            ])
        );
        assert!(updater["pubkey"].as_str().is_some_and(|k| k.len() > 40));
        assert_eq!(conf["bundle"]["createUpdaterArtifacts"], true);
    }

    /// End to end against a local static server: `NOMAILER_UPDATE_TEST_DIR`
    /// holds `<channel>/latest.json` and the update archive with its `.sig`
    /// made by `tauri build` with `createUpdaterArtifacts` and a test key
    /// (the `.app.tar.gz` on macOS), `NOMAILER_UPDATE_TEST_PUBKEY` the content
    /// of the matching public key, `NOMAILER_UPDATE_TEST_CHANNEL` the channel
    /// and `NOMAILER_UPDATE_TEST_VERSION` the version the manifest offers.
    /// Installs into a temporary bundle, never the running app.
    #[test]
    #[ignore = "needs a test manifest and key, see the doc comment"]
    fn update_from_a_local_server() {
        tauri::async_runtime::block_on(update_from_a_local_server_inner());
    }

    async fn update_from_a_local_server_inner() {
        use std::io::{Read, Write};
        use tauri::test::{mock_builder, mock_context, noop_assets};

        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n} is not set"));
        let dir = std::path::PathBuf::from(var("NOMAILER_UPDATE_TEST_DIR"));
        let channel = Channel::parse(&var("NOMAILER_UPDATE_TEST_CHANNEL")).unwrap();
        let offered = var("NOMAILER_UPDATE_TEST_VERSION");

        // A static file server on a free port.
        let listener = std::net::TcpListener::bind("127.0.0.1:18765").unwrap();
        let port = listener.local_addr().unwrap().port();
        let root = dir.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let file = root.join(path.trim_start_matches('/'));
                let (status, body) = match std::fs::read(&file) {
                    Ok(b) => ("200 OK", b),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        let mut context = mock_context(noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".to_owned(),
            serde_json::json!({
                "pubkey": var("NOMAILER_UPDATE_TEST_PUBKEY"),
                "requireSignedVersion": true,
                "dangerousInsecureTransportProtocol": true
            }),
        );
        let app = mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();

        // The "installed" app: a bundle with an old version.
        let install = std::env::temp_dir().join(format!("nomailer-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&install);
        let bundle = install.join("nomailer.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/MacOS/nomailer"), b"old").unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), b"old").unwrap();

        let template = format!("http://127.0.0.1:{port}/{{channel}}/latest.json");
        let url = endpoint(Some(&template), channel).unwrap().unwrap();
        let updater = app
            .handle()
            .updater_builder()
            .endpoints(vec![url])
            .unwrap()
            .executable_path(bundle.join("Contents/MacOS/nomailer"))
            // The mock app has a version of its own; the plugin's own
            // "newer than the running version" rule is not what is tested.
            .version_comparator(|_, _| true)
            .build()
            .unwrap();
        let update = updater
            .check()
            .await
            .unwrap()
            .expect("an update is offered");
        assert_eq!(update.version, offered);
        update.download_and_install(|_, _| {}, || {}).await.unwrap();
        let plist = std::fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap();
        assert!(
            plist.contains(&offered),
            "the installed bundle is the new one"
        );
        std::fs::remove_dir_all(&install).unwrap();
    }

    /// The title bar of the main window shows the version and offers updates
    /// (card ux-66), so that window must be granted the update commands.
    #[test]
    fn the_main_window_may_read_the_version_and_install_updates() {
        let main: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let granted: Vec<&str> = main["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p.as_str())
            .collect();
        for needed in [
            "allow-get-update-state",
            "allow-check-for-update",
            "allow-install-update",
        ] {
            assert!(granted.contains(&needed), "main.json lacks {needed}");
        }
    }
}
