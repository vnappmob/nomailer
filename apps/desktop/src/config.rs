//! Where the shell keeps its data, and its small settings file.
//!
//! `NOMAILER_DATA_DIR` moves everything the shell writes to another
//! directory and gives the Keychain items a separate service name, so tests
//! and development runs cannot touch the user's real database or passwords.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_VAR: &str = "NOMAILER_DATA_DIR";

/// Keychain service name of the real application.
pub const KEYCHAIN_SERVICE: &str = "com.vnappmob.nomailer";

/// Where the database and settings live, and under which Keychain service
/// the passwords are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub dir: PathBuf,
    pub keychain_service: String,
}

/// Picks the data directory: the override when it is not empty, else the
/// operating system's application data directory.
pub fn locate(override_dir: Option<&str>, default_dir: PathBuf) -> Location {
    match override_dir.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => Location {
            dir: PathBuf::from(dir),
            keychain_service: format!("{KEYCHAIN_SERVICE}.test"),
        },
        None => Location {
            dir: default_dir,
            keychain_service: KEYCHAIN_SERVICE.to_owned(),
        },
    }
}

/// Like [`locate`], but a debug build without the override keeps its data
/// apart from an installed release: the directory's name gets the suffix
/// `.dev`, and so does the Keychain service (D58). A development run that
/// migrated the release's database would stop the release from starting.
pub fn locate_build(override_dir: Option<&str>, default_dir: PathBuf, debug: bool) -> Location {
    let location = locate(override_dir, default_dir);
    if !debug || location.keychain_service != KEYCHAIN_SERVICE {
        return location;
    }
    let mut name = location.dir.file_name().unwrap_or_default().to_os_string();
    name.push(".dev");
    Location {
        dir: location.dir.with_file_name(name),
        keychain_service: format!("{KEYCHAIN_SERVICE}.dev"),
    }
}

pub fn locate_from_env(default_dir: PathBuf) -> Location {
    locate_build(
        std::env::var(DATA_DIR_VAR).ok().as_deref(),
        default_dir,
        cfg!(debug_assertions),
    )
}

/// What the reading pane does with remote images (Settings, Privacy).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RemoteImages {
    /// Never loaded ("Never load").
    Block,
    /// Blocked until the reader asks for them, or the sender is trusted.
    /// The default (D52).
    #[default]
    Ask,
    /// Always loaded.
    Always,
}

impl RemoteImages {
    pub fn name(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Ask => "ask",
            Self::Always => "always",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "block" => Some(Self::Block),
            "ask" => Some(Self::Ask),
            "always" => Some(Self::Always),
            _ => None,
        }
    }
}

/// Where a message is, as far as remote images are concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// In a mailbox with the role Junk: never loaded.
    pub junk: bool,
    /// In a mailbox with the role Sent or Drafts: loaded under `ask`.
    pub own: bool,
}

/// What the shell decided for a message's remote images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageDecision {
    Allowed,
    Blocked,
    /// Blocked because the message is in Junk, whatever else says.
    Junk,
}

/// The sender's domain, lower case, when the address has one.
pub fn domain_of(address: &str) -> Option<String> {
    let (_, domain) = address.trim().rsplit_once('@')?;
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    (!domain.is_empty()).then_some(domain)
}

/// Whether a message's remote images are loaded (card ux-45, D52). In
/// order: Junk never; `block` never; `always` always; under `ask` the
/// reader's choice for this message (`show_now`), a trusted address or
/// domain, or a message in Sent or Drafts. Anything unknown means blocked.
pub fn decide_images(
    settings: &Stored,
    sender: Option<&str>,
    place: Placement,
    show_now: bool,
) -> ImageDecision {
    if place.junk {
        return ImageDecision::Junk;
    }
    let allowed = match settings.remote_images {
        RemoteImages::Always => true,
        RemoteImages::Block => false,
        RemoteImages::Ask => {
            show_now
                || place.own
                || sender.is_some_and(|s| {
                    let s = s.trim();
                    settings
                        .allowed_senders
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(s))
                        || domain_of(s).is_some_and(|d| {
                            settings
                                .allowed_domains
                                .iter()
                                .any(|a| a.eq_ignore_ascii_case(&d))
                        })
                })
        }
    };
    if allowed {
        ImageDecision::Allowed
    } else {
        ImageDecision::Blocked
    }
}

/// The saved settings. A missing field takes its default, so a file written
/// by an older version still loads.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Stored {
    pub notifications: bool,
    pub remote_images: RemoteImages,
    /// Addresses (lower case) whose messages may show remote images.
    pub allowed_senders: Vec<String>,
    /// Domains (lower case) whose senders may show remote images; never a
    /// public mail provider (D52).
    pub allowed_domains: Vec<String>,
    /// The one-time move of `block` to `ask` (D52) has run.
    pub remote_images_migrated: bool,
    /// The account new messages are sent from; `None` is the first account.
    pub default_account: Option<i64>,
    /// Unread count of the Inboxes on the Dock icon.
    pub dock_badge: bool,
    /// Per account (local id as text): the mailboxes (local ids) that raise a
    /// notification. An account without an entry notifies for its Inbox only.
    pub notify_mailboxes: BTreeMap<String, Vec<i64>>,
    /// The release channel the updater follows (Settings, About).
    pub update_channel: crate::updates::Channel,
    /// Accounts (local ids) whose server sends meeting invitations for
    /// calendar writes, as the last sync found; kept so that the editor
    /// offers Send while offline.
    pub scheduling_accounts: Vec<i64>,
    /// Accounts whose server sends no meeting invitations, so the editor
    /// sends them as mail through the paired mail account (card p5-15,
    /// D83), as the last sync found.
    #[serde(default)]
    pub imip_accounts: Vec<i64>,
    /// Accounts whose server sends the user's replies to invitations
    /// itself when the stored participation changes (card p5-15, D83).
    #[serde(default)]
    pub server_reply_accounts: Vec<i64>,
    /// Accounts whose server lists every message id, so the app fills each
    /// folder in the background instead of offering Load older (D49).
    pub backfill_accounts: Vec<i64>,
    /// Accounts whose server can search message contents, as the last sync
    /// found; the search coverage hint reads it (card ux-36, D49).
    pub server_search_accounts: Vec<i64>,
    /// Accounts (local ids) whose server offers no calendars, as the last
    /// sync found; the module rail hides Calendar for them (card p5-06).
    pub no_calendar_accounts: Vec<i64>,
    /// Likewise for contacts.
    pub no_contacts_accounts: Vec<i64>,
    /// Per account (local id as text): the longest delay in seconds the
    /// server accepts for sending later, as the last sync found; an account
    /// without an entry cannot hold a message, so Send later waits in the
    /// local queue (card p4-13).
    pub delayed_send_limits: BTreeMap<String, u64>,
    /// Per account (local id as text): the most attachment bytes one message
    /// may carry, as the server stated it; an account without an entry uses
    /// the core's default (card p4-20).
    pub attachment_limits: BTreeMap<String, u64>,
    /// Per account (local id as text): whether the server returns delivery
    /// status notifications on request, as the last sync found; the
    /// composer offers "Request a delivery receipt" only then (card p4-14).
    pub delivery_receipts: BTreeMap<String, bool>,
    /// Per account (local id as text): the master list of categories, a
    /// preference of this device (D43, card p4-23).
    pub categories: BTreeMap<String, Vec<CategoryEntry>>,
    /// Accounts (local ids) whose local mail is uploaded to their server
    /// once the folders of the server they switched to are listed (card
    /// ux-41, D51, "Choice at the switch").
    pub pending_uploads: Vec<i64>,
    /// Per account (local id as text): the last ManageSieve probe of an
    /// IMAP account, or the last read of a POP3 account's server filters
    /// and quota, so a restart does not dial port 4190 again before it is
    /// due (card p2-36).
    pub sieve_checks: BTreeMap<String, crate::imap_pool::SieveCheck>,
    /// Accounts added while their organization had turned sending from mail
    /// apps off (SMTP AUTH, card ux-62, D84); cleared once a message from
    /// the account is sent.
    pub sending_off: Vec<i64>,
    /// "Show NoMailer in the menu bar" (card ux-107, D102): the tray icon,
    /// and closing the main window keeps the app running.
    pub tray: bool,
    /// "Show senders, subjects and meeting titles" in the tray menu; off
    /// shows counts and meeting times only.
    pub tray_details: bool,
    /// The one-time "NoMailer is still running" notification was posted.
    pub tray_notice_shown: bool,
    /// Settings, Diagnostics, "Support contact" (card ux-127, D104): the
    /// address Report a problem sends to; empty means save to a file only.
    pub support_contact: String,
}

/// One category of an account's master list: its name as the user wrote it
/// and a colour of the calendar palette, 1 to 8.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CategoryEntry {
    pub name: String,
    pub colour: u8,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            notifications: true,
            remote_images: RemoteImages::Ask,
            allowed_senders: Vec::new(),
            allowed_domains: Vec::new(),
            remote_images_migrated: false,
            default_account: None,
            dock_badge: true,
            notify_mailboxes: BTreeMap::new(),
            update_channel: crate::updates::Channel::Stable,
            scheduling_accounts: Vec::new(),
            imip_accounts: Vec::new(),
            server_reply_accounts: Vec::new(),
            backfill_accounts: Vec::new(),
            server_search_accounts: Vec::new(),
            no_calendar_accounts: Vec::new(),
            no_contacts_accounts: Vec::new(),
            delayed_send_limits: BTreeMap::new(),
            delivery_receipts: BTreeMap::new(),
            categories: BTreeMap::new(),
            pending_uploads: Vec::new(),
            attachment_limits: BTreeMap::new(),
            sieve_checks: BTreeMap::new(),
            sending_off: Vec::new(),
            tray: true,
            tray_details: true,
            tray_notice_shown: false,
            support_contact: String::new(),
        }
    }
}

/// The shell's settings, kept in `settings.json`. It holds no secret.
pub struct Settings {
    path: PathBuf,
    current: Mutex<Stored>,
}

impl Settings {
    /// Reads the file; a missing or unreadable file gives the defaults
    /// (notifications on, remote images asked about). A file written before
    /// D52 that holds `block`, then the default, is moved to `ask` once.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("settings.json");
        let parsed = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok());
        // A file that cannot be understood is left as it is, not replaced
        // by the defaults.
        let readable = parsed.is_some();
        let mut current = parsed.unwrap_or_default();
        if !current.remote_images_migrated {
            if current.remote_images == RemoteImages::Block {
                current.remote_images = RemoteImages::Ask;
            }
            current.remote_images_migrated = true;
            // Best effort: if the write fails, the move runs again next time.
            if readable && let Ok(json) = serde_json::to_vec(&current) {
                let _ = std::fs::write(&path, json);
            }
        }
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// The directory that holds `settings.json`: the app's data directory.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or_else(|| Path::new("."))
    }

    pub fn get(&self) -> Stored {
        self.current.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Applies `change` and writes the file; the change is kept in memory
    /// only if the write succeeds.
    pub fn update(&self, change: impl FnOnce(&mut Stored)) -> Result<(), String> {
        let mut guard = self
            .current
            .lock()
            .map_err(|_| "The setting could not be saved.".to_owned())?;
        let mut next = guard.clone();
        change(&mut next);
        let json =
            serde_json::to_vec(&next).map_err(|_| "The setting could not be saved.".to_owned())?;
        std::fs::write(&self.path, json)
            .map_err(|e| format!("The setting could not be saved ({e})."))?;
        *guard = next;
        Ok(())
    }

    pub fn notifications(&self) -> bool {
        self.get().notifications
    }

    pub fn set_notifications(&self, on: bool) -> Result<(), String> {
        self.update(|s| s.notifications = on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default() -> PathBuf {
        PathBuf::from("/real/app/data")
    }

    #[test]
    fn without_an_override_the_real_directory_and_service_are_used() {
        let l = locate(None, default());
        assert_eq!(l.dir, default());
        assert_eq!(l.keychain_service, KEYCHAIN_SERVICE);
        assert_eq!(locate(Some("  "), default()), l);
    }

    #[test]
    fn an_override_moves_the_data_and_the_keychain_service() {
        let l = locate(Some("/tmp/x"), default());
        assert_eq!(l.dir, PathBuf::from("/tmp/x"));
        assert_ne!(l.keychain_service, KEYCHAIN_SERVICE);
    }

    #[test]
    fn a_debug_build_keeps_its_data_apart_from_a_release() {
        let release = locate_build(None, default(), false);
        assert_eq!(release, locate(None, default()));
        let debug = locate_build(None, default(), true);
        assert_eq!(debug.dir, PathBuf::from("/real/app/data.dev"));
        assert_eq!(debug.keychain_service, format!("{KEYCHAIN_SERVICE}.dev"));
        assert_eq!(
            locate_build(Some("/tmp/x"), default(), true),
            locate(Some("/tmp/x"), default())
        );
    }

    #[test]
    fn the_support_contact_defaults_to_empty_and_persists() {
        let dir = std::env::temp_dir().join(format!("nomailer-support-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("settings.json"));
        let settings = Settings::load(&dir);
        assert_eq!(settings.get().support_contact, "");
        settings
            .update(|s| s.support_contact = "support@example.test".into())
            .unwrap();
        assert_eq!(
            Settings::load(&dir).get().support_contact,
            "support@example.test"
        );
        // A file from before card ux-127 has no such field.
        std::fs::write(dir.join("settings.json"), br#"{"tray":false}"#).unwrap();
        assert_eq!(Settings::load(&dir).get().support_contact, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notifications_default_to_on_and_persist() {
        let dir = std::env::temp_dir().join(format!("nomailer-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("settings.json"));
        let s = Settings::load(&dir);
        assert!(s.notifications());
        s.set_notifications(false).unwrap();
        assert!(!s.notifications());
        assert!(!Settings::load(&dir).notifications());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remote_images_are_asked_about_by_default() {
        let s = Stored::default();
        assert_eq!(s.remote_images, RemoteImages::Ask);
        let place = Placement::default();
        assert_eq!(
            decide_images(&s, Some("a@example.test"), place, false),
            ImageDecision::Blocked
        );
        // A file that cannot be understood gives the defaults.
        let dir = std::env::temp_dir().join(format!("nomailer-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), b"{\"remote_images\":\"x\"}").unwrap();
        assert_eq!(Settings::load(&dir).get().remote_images, RemoteImages::Ask);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(RemoteImages::parse("everything"), None);
    }

    /// D52: `block` was the default, so a file from before holding it is
    /// moved to `ask` once; a later choice of `block` stays.
    /// A settings file that cannot be read is left alone by the one-time
    /// move: only a file that was understood is written back.
    #[test]
    fn an_unreadable_settings_file_is_not_overwritten_by_the_move() {
        let dir = std::env::temp_dir().join(format!("nomailer-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = br#"{"remote_images":"x","allowed_senders":["a@example.test"]}"#;
        std::fs::write(dir.join("settings.json"), bytes).unwrap();
        assert_eq!(Settings::load(&dir).get().remote_images, RemoteImages::Ask);
        assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn block_is_moved_to_ask_once() {
        let dir = std::env::temp_dir().join(format!("nomailer-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            br#"{"notifications":false,"remote_images":"block","allowed_senders":["a@example.test"]}"#,
        )
        .unwrap();
        let s = Settings::load(&dir);
        let now = s.get();
        assert_eq!(now.remote_images, RemoteImages::Ask);
        assert!(now.remote_images_migrated);
        assert!(!now.notifications);
        assert_eq!(now.allowed_senders, ["a@example.test"]);
        // Written back at once.
        assert_eq!(Settings::load(&dir).get().remote_images, RemoteImages::Ask);
        // "Never load" chosen afterwards survives the next start.
        s.update(|v| v.remote_images = RemoteImages::Block).unwrap();
        assert_eq!(
            Settings::load(&dir).get().remote_images,
            RemoteImages::Block
        );
        // `always` is never touched.
        std::fs::write(dir.join("settings.json"), br#"{"remote_images":"always"}"#).unwrap();
        assert_eq!(
            Settings::load(&dir).get().remote_images,
            RemoteImages::Always
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_policy_decides_who_may_load_images() {
        use ImageDecision::{Allowed, Blocked, Junk};
        let ask = Stored {
            allowed_senders: vec!["news@harbor.example.test".to_owned()],
            allowed_domains: vec!["shop.example.test".to_owned()],
            ..Stored::default()
        };
        let none = Placement::default();
        let junk = Placement {
            junk: true,
            own: false,
        };
        let own = Placement {
            junk: false,
            own: true,
        };
        let known = Some("News@Harbor.example.test");
        let other = Some("x@example.test");
        // Ask loads for trusted addresses and domains, on request, and in Sent/Drafts.
        assert_eq!(decide_images(&ask, known, none, false), Allowed);
        assert_eq!(
            decide_images(&ask, Some("deals@SHOP.example.test"), none, false),
            Allowed
        );
        // The exact domain only, not a subdomain or a look-alike.
        assert_eq!(
            decide_images(&ask, Some("a@mail.shop.example.test"), none, false),
            Blocked
        );
        assert_eq!(
            decide_images(&ask, Some("a@shop.example.test.evil.test"), none, false),
            Blocked
        );
        assert_eq!(decide_images(&ask, other, none, false), Blocked);
        assert_eq!(decide_images(&ask, None, none, false), Blocked);
        assert_eq!(decide_images(&ask, other, none, true), Allowed);
        assert_eq!(decide_images(&ask, other, own, false), Allowed);
        // Junk wins over everything.
        assert_eq!(decide_images(&ask, known, junk, true), Junk);
        let always = Stored {
            remote_images: RemoteImages::Always,
            ..Stored::default()
        };
        assert_eq!(decide_images(&always, None, none, false), Allowed);
        assert_eq!(decide_images(&always, None, junk, false), Junk);
        // Block ignores the list, the folder and the reader's choice.
        let block = Stored {
            remote_images: RemoteImages::Block,
            ..ask.clone()
        };
        assert_eq!(decide_images(&block, known, own, true), Blocked);
    }

    #[test]
    fn privacy_and_notification_settings_persist() {
        let dir = std::env::temp_dir().join(format!("nomailer-privacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("settings.json"));
        let s = Settings::load(&dir);
        s.update(|v| {
            v.remote_images = RemoteImages::Ask;
            v.allowed_senders.push("a@example.test".into());
            v.default_account = Some(2);
            v.dock_badge = false;
            v.notify_mailboxes.insert("1".into(), vec![4, 5]);
            v.update_channel = crate::updates::Channel::Beta;
        })
        .unwrap();
        let back = Settings::load(&dir).get();
        assert_eq!(back.remote_images, RemoteImages::Ask);
        assert_eq!(back.allowed_senders, ["a@example.test"]);
        assert_eq!(back.default_account, Some(2));
        assert!(!back.dock_badge);
        assert_eq!(back.notify_mailboxes["1"], [4, 5]);
        assert_eq!(back.update_channel, crate::updates::Channel::Beta);
        assert!(back.notifications);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_tray_is_on_by_default_also_for_an_older_file() {
        let fresh = Stored::default();
        assert!(fresh.tray && fresh.tray_details && !fresh.tray_notice_shown);
        // A file written before card ux-107 has none of the fields.
        let old: Stored = serde_json::from_str(r#"{"notifications":false}"#).unwrap();
        assert!(old.tray && old.tray_details && !old.tray_notice_shown);
        assert!(!old.notifications);
        let off: Stored =
            serde_json::from_str(r#"{"tray":false,"tray_details":false,"tray_notice_shown":true}"#)
                .unwrap();
        assert!(!off.tray && !off.tray_details && off.tray_notice_shown);
    }
}
