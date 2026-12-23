//! Posting system notifications and routing what the user does with them
//! (card p2-39, D86).
//!
//! New-mail notifications (`notify.rs`) and reminders (`reminders.rs`) post
//! through [`post`]. A click on a notification, or on one of its actions,
//! comes back to [`respond`] as an action id and the notification's `extra`
//! data, which hands it to each module; each ignores notifications without
//! its own keys.
//!
//! - **macOS, running from an app bundle:** `UNUserNotificationCenter`. A
//!   notification is added and forgotten; the centre's delegate reports
//!   responses. Nothing waits or polls. The Tauri plugin is not used for
//!   showing: with an action handler registered it waits for each response
//!   on a thread of its own, through `NSUserNotificationCenter`, polling the
//!   delivered notifications twice a second until the user acts.
//! - **macOS, a binary outside a bundle** (`tauri dev`, test binaries):
//!   `UNUserNotificationCenter` raises an exception there, so the plugin
//!   shows the notification without an action handler, which returns once
//!   it is delivered (at most about two seconds). Clicks are not reported.
//! - **Windows and Linux:** the plugin with an action handler, except the
//!   notifications with actions on Windows, which `win_toast.rs` shows with
//!   a menu (card ux-138). For the plugin's, Windows waits on a channel (no polling) while the toast is on screen;
//!   Linux listens on one D-Bus connection for all notifications.
//!
//! Nothing here logs titles, bodies or ids.

use std::collections::HashMap;

use serde_json::{Map, Value};
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;
#[cfg(not(target_os = "macos"))]
use tauri_plugin_notification::{Action, ActionType};

/// The action id of a click on the notification itself, on every platform.
pub const TAP: &str = "tap";

/// One notification to post.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Post {
    pub title: String,
    pub body: String,
    /// The action category ([`CATEGORIES`]), for notifications with buttons.
    pub category: Option<&'static str>,
    /// Ids that tell [`respond`] what the notification is about.
    pub extra: Map<String, Value>,
}

/// A group of actions a notification can offer: id, then each action's id
/// and label.
pub type Category = (&'static str, &'static [(&'static str, &'static str)]);

/// Every category the app uses, registered once at start-up.
const CATEGORIES: &[Category] = &[crate::reminders::CATEGORY];

/// Starts reporting responses to notifications. Runs once, on the main
/// thread, during start-up, before any notification is posted.
pub fn start(handle: &AppHandle) {
    #[cfg(target_os = "macos")]
    mac::start(handle, CATEGORIES);
    #[cfg(not(target_os = "macos"))]
    {
        let types = CATEGORIES
            .iter()
            .map(|(id, actions)| {
                ActionType::builder(*id)
                    .actions(
                        actions
                            .iter()
                            .map(|(a, label)| Action::builder(*a, *label).build())
                            .collect(),
                    )
                    .build()
            })
            .collect();
        let _ = handle.notification().register_action_types(types);
        let for_actions = handle.clone();
        let _ = handle.notification().on_action(move |performed| {
            if let Some(notification) = performed.notification() {
                respond(&for_actions, performed.action_id(), notification.extra());
            }
        });
    }
}

/// Posts a notification. Failures are ignored: a missing permission or
/// notification service must not break a sync or a reminder.
pub fn post(handle: &AppHandle, post: Post) {
    #[cfg(target_os = "macos")]
    if mac::post(post.clone()) {
        return;
    }
    #[cfg(target_os = "windows")]
    if post.category.is_some() && windows_menu(handle, &post) {
        return;
    }
    let builder = handle
        .notification()
        .builder()
        .title(&post.title)
        .body(&post.body);
    // Without a bundle on macOS the plugin's actions would need an action
    // handler, which is what makes it wait; the notification goes without.
    #[cfg(not(target_os = "macos"))]
    let builder = {
        let mut builder = builder;
        if let Some(category) = post.category {
            builder = builder.action_type_id(category);
        }
        for (key, value) in post.extra {
            builder = builder.extra(key, value);
        }
        builder
    };
    let _ = builder.show();
}

/// Shows an event reminder with its snooze times in a menu; `false` when
/// the system refused it, and the plugin's buttons are the fallback.
#[cfg(target_os = "windows")]
fn windows_menu(handle: &AppHandle, post: &Post) -> bool {
    // PowerShell's id: an app that is not installed has none of its own that
    // Windows knows. The plugin chooses in the same way.
    const NOT_INSTALLED: &str =
        r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";
    let built_here = tauri::utils::platform::current_exe().is_ok_and(|exe| {
        exe.parent()
            .is_some_and(|dir| dir.ends_with(r"target\debug") || dir.ends_with(r"target\release"))
    });
    let app_id = if built_here {
        NOT_INSTALLED
    } else {
        handle.config().identifier.as_str()
    };
    let xml = crate::win_toast::xml(
        &post.title,
        &post.body,
        crate::reminders::MENU,
        crate::reminders::DISMISS,
    );
    let (handle, extra) = (handle.clone(), post.extra.clone().into_iter().collect());
    crate::win_toast::show(app_id, &xml, TAP, move |action| {
        respond(&handle, action, &extra);
    })
    .is_ok()
}

/// Asks for the notification permission now, once per run, instead of just
/// before the first notification (card ux-111). A fresh install syncs its
/// first mail silently, so that notification may not come for a long time,
/// and the Dock badge needs the permission too (unverified). Does nothing
/// outside a macOS app bundle, where the system asks nothing.
pub fn request_permission(handle: &AppHandle) {
    #[cfg(target_os = "macos")]
    mac::request_early(handle);
    #[cfg(not(target_os = "macos"))]
    let _ = handle;
}

/// Hands a response to the modules that post notifications.
pub fn respond(handle: &AppHandle, action: &str, extra: &HashMap<String, Value>) {
    crate::notify::on_response(handle, action, extra);
    crate::reminders::on_response(handle, action, extra);
    crate::tray::on_response(handle, action, extra);
}

/// The `extra` data as it travels in a notification's `userInfo` on macOS:
/// one JSON string, so the dictionary holds only property-list values.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn encode(extra: &Map<String, Value>) -> String {
    Value::Object(extra.clone()).to_string()
}

/// The `extra` data read back from [`encode`]; empty when it is missing or
/// unreadable, which every module ignores.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn decode(payload: Option<&str>) -> HashMap<String, Value> {
    payload
        .and_then(|p| serde_json::from_str::<HashMap<String, Value>>(p).ok())
        .unwrap_or_default()
}

/// The action id the modules see for a response on macOS: [`TAP`] for a
/// click on the notification itself, the action's own id otherwise, and
/// `None` for anything else (a dismissal, which the app does not ask for).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn action_name(raw: &str, is_default: bool, is_dismiss: bool) -> Option<&str> {
    if is_default {
        Some(TAP)
    } else if is_dismiss || raw.is_empty() {
        None
    } else {
        Some(raw)
    }
}

/// A unique request identifier: a request with the identifier of one still
/// shown replaces it, so identifiers differ across app runs as well.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn identifier(started_ms: i64, sequence: u64) -> String {
    format!("nomailer-{started_ms}-{sequence}")
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock, PoisonError};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, MainThreadMarker, define_class, msg_send};
    use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSSet, NSString, ns_string};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
        UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
        UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier,
        UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
        UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use tauri::{AppHandle, Manager};

    use super::{Category, Post};

    /// Set by [`start`] when the app runs from a bundle and the centre is
    /// used; `None` otherwise, and then [`post`] declines.
    static HANDLE: OnceLock<AppHandle> = OnceLock::new();

    /// Whether the permission was asked for in this run, and what waits for
    /// the answer.
    static AUTHORIZATION: Mutex<Authorization> = Mutex::new(Authorization::NotAsked);

    enum Authorization {
        NotAsked,
        Asking(Vec<Post>),
        Asked,
    }

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    static STARTED_MS: OnceLock<i64> = OnceLock::new();

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements, and the class
        // has no `Drop` implementation.
        #[unsafe(super(NSObject))]
        #[name = "NoMailerNotificationDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        // SAFETY: the method signatures match the protocol's declarations in
        // `objc2-user-notifications`, which are generated from the SDK.
        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// A notification that arrives while the app is in front goes to
            /// Notification Centre without a banner, as it did with
            /// `NSUserNotificationCenter`.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                completion.call((UNNotificationPresentationOptions::List,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                completion: &block2::DynBlock<dyn Fn()>,
            ) {
                let raw = response.actionIdentifier();
                // SAFETY: the framework defines these as constant strings
                // that live for the whole process.
                let (default, dismiss) = unsafe {
                    (
                        raw.isEqualToString(UNNotificationDefaultActionIdentifier),
                        raw.isEqualToString(UNNotificationDismissActionIdentifier),
                    )
                };
                let raw = raw.to_string();
                let action = super::action_name(&raw, default, dismiss).map(str::to_owned);
                let payload = payload_of(response);
                // The centre is told at once; the work runs on a short-lived
                // thread, since it may open windows and write to the store.
                completion.call(());
                let (Some(action), Some(handle)) = (action, HANDLE.get()) else {
                    return;
                };
                let handle = handle.clone();
                let _ = std::thread::Builder::new()
                    .name("notification-response".into())
                    .spawn(move || {
                        let extra = super::decode(payload.as_deref());
                        super::respond(&handle, &action, &extra);
                    });
            }
        }
    );

    /// The encoded `extra` data of the notification a response is about.
    fn payload_of(response: &UNNotificationResponse) -> Option<String> {
        let info = response.notification().request().content().userInfo();
        // The `userInfo` key that holds the encoded `extra` data.
        let value = info.objectForKey(ns_string!("nomailer"))?;
        value.downcast::<NSString>().ok().map(|s| s.to_string())
    }

    /// Whether the process runs from an app bundle with an identifier.
    /// `currentNotificationCenter` raises an Objective-C exception otherwise
    /// (`bundleProxyForCurrentProcess is nil`), which would end the process.
    fn bundled() -> bool {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier().is_some() && bundle.bundlePath().hasSuffix(ns_string!(".app"))
    }

    pub fn start(handle: &AppHandle, categories: &[Category]) {
        // The delegate is set before the first notification and on the main
        // thread, where Tauri runs `setup`.
        if MainThreadMarker::new().is_none() || !bundled() || HANDLE.get().is_some() {
            return;
        }
        // Set first, so a response that arrives as soon as the delegate is
        // in place finds the handle.
        let _ = HANDLE.set(handle.clone());
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate: Retained<Delegate> = {
            let this = Delegate::alloc().set_ivars(());
            // SAFETY: `init` of `NSObject`, called once on a fresh allocation.
            unsafe { msg_send![super(this), init] }
        };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The centre holds its delegate weakly; this one lives as long as
        // the process.
        std::mem::forget(delegate);
        let list: Vec<Retained<UNNotificationCategory>> = categories
            .iter()
            .map(|(id, actions)| {
                let actions: Vec<Retained<UNNotificationAction>> = actions
                    .iter()
                    .map(|(a, label)| {
                        UNNotificationAction::actionWithIdentifier_title_options(
                            &NSString::from_str(a),
                            &NSString::from_str(label),
                            UNNotificationActionOptions::empty(),
                        )
                    })
                    .collect();
                UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                    &NSString::from_str(id),
                    &NSArray::from_retained_slice(&actions),
                    &NSArray::new(),
                    UNNotificationCategoryOptions::empty(),
                )
            })
            .collect();
        center.setNotificationCategories(&NSSet::from_retained_slice(&list));
        let _ = STARTED_MS.set(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        );
    }

    /// Posts through the centre; `false` when it is not in use, so the caller
    /// falls back to the plugin.
    pub fn post(post: Post) -> bool {
        let Some(handle) = HANDLE.get() else {
            return false;
        };
        let mut state = AUTHORIZATION.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut *state {
            Authorization::Asked => {
                drop(state);
                on_main(handle, vec![post]);
            }
            Authorization::Asking(waiting) => waiting.push(post),
            Authorization::NotAsked => {
                *state = Authorization::Asking(vec![post]);
                drop(state);
                ask(handle);
            }
        }
        true
    }

    /// Asks for the permission now when nothing has asked yet this run. A
    /// request already pending or answered is left alone, so the system is
    /// never asked twice; posts made while this one is pending wait for it
    /// through the same state as in [`post`].
    pub fn request_early(handle: &AppHandle) {
        if HANDLE.get().is_none() {
            return;
        }
        let mut state = AUTHORIZATION.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, Authorization::NotAsked) {
            *state = Authorization::Asking(Vec::new());
            drop(state);
            ask(handle);
        }
    }

    /// Asks for the permission once per run, before the first notification.
    /// The system shows its prompt only the first time an app asks; later
    /// calls answer from the user's setting. What was posted meanwhile is
    /// added once the answer is in, whatever it is: a refused request fails
    /// quietly.
    fn ask(handle: &AppHandle) {
        let for_answer = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let answered = RcBlock::new(move |_granted: Bool, _error: *mut NSError| {
                let waiting = {
                    let mut state = AUTHORIZATION.lock().unwrap_or_else(PoisonError::into_inner);
                    match std::mem::replace(&mut *state, Authorization::Asked) {
                        Authorization::Asking(waiting) => waiting,
                        _ => Vec::new(),
                    }
                };
                on_main(&for_answer, waiting);
                // A badge set before the answer was not shown (unverified):
                // set it again now. Off the system's queue, since it reads
                // the store.
                let for_badge = for_answer.clone();
                let _ = std::thread::Builder::new()
                    .name("notification-badge".into())
                    .spawn(move || {
                        if let Some(app) = for_badge.try_state::<std::sync::Arc<crate::mail::App>>()
                        {
                            crate::notify::refresh_badge(&app);
                        }
                    });
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .requestAuthorizationWithOptions_completionHandler(
                    // Badge too: once the app is registered with the centre,
                    // the system's "Badge app icon" switch may also govern
                    // the Dock badge the shell sets (unverified).
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge,
                    &answered,
                );
        });
    }

    /// Adds the notifications on the main thread. The centre may be used
    /// from any thread, but its objects are made where they are used.
    fn on_main(handle: &AppHandle, posts: Vec<Post>) {
        if posts.is_empty() {
            return;
        }
        let _ = handle.run_on_main_thread(move || {
            let center = UNUserNotificationCenter::currentNotificationCenter();
            for post in posts {
                add(&center, &post);
            }
        });
    }

    fn add(center: &UNUserNotificationCenter, post: &Post) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&post.title));
        content.setBody(&NSString::from_str(&post.body));
        if let Some(category) = post.category {
            content.setCategoryIdentifier(&NSString::from_str(category));
        }
        let payload = NSString::from_str(&super::encode(&post.extra));
        let info: Retained<NSDictionary<NSString, NSString>> =
            NSDictionary::from_slices(&[ns_string!("nomailer")], &[&*payload]);
        // SAFETY: `userInfo` must hold only property-list values; this one
        // holds one string under a string key. The generic parameters of
        // `NSDictionary` are compile-time only, so the cast changes no
        // object.
        unsafe {
            let info: Retained<NSDictionary> = Retained::cast_unchecked(info);
            content.setUserInfo(&info);
        }
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let id = super::identifier(STARTED_MS.get().copied().unwrap_or(0), sequence);
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&id),
            &content,
            None,
        );
        center.addNotificationRequest_withCompletionHandler(&request, None);
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_binary_outside_a_bundle_is_not_bundled() {
            // The test binary is not an app bundle, so the centre is never
            // touched here and posting falls back to the plugin.
            assert!(!super::bundled());
            assert!(super::HANDLE.get().is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_data_survives_the_user_info_round_trip() {
        let mut extra = Map::new();
        extra.insert("mailAccount".into(), Value::from(1));
        extra.insert("recurrenceId".into(), Value::from("2027-01-01T09:00:00"));
        let back = decode(Some(&encode(&extra)));
        assert_eq!(back.get("mailAccount"), Some(&Value::from(1)));
        assert_eq!(
            back.get("recurrenceId"),
            Some(&Value::from("2027-01-01T09:00:00"))
        );
    }

    #[test]
    fn missing_or_unreadable_payloads_route_nowhere() {
        assert!(decode(None).is_empty());
        assert!(decode(Some("not json")).is_empty());
        assert!(decode(Some("[1,2]")).is_empty());
    }

    #[test]
    fn a_click_is_a_tap_and_a_dismissal_is_ignored() {
        assert_eq!(action_name("anything", true, false), Some(TAP));
        assert_eq!(action_name("dismiss-system", false, true), None);
        assert_eq!(action_name("snooze-5", false, false), Some("snooze-5"));
        assert_eq!(action_name("", false, false), None);
    }

    #[test]
    fn identifiers_differ_within_and_across_runs() {
        assert_ne!(identifier(1, 0), identifier(1, 1));
        assert_ne!(identifier(1, 0), identifier(2, 0));
    }
}
