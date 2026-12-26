//! nomailer desktop shell.
//!
//! Hosts the shared Svelte UI in the system webview and exposes the core to it
//! through allow-listed commands. It supplies the core's shell services: HTTP
//! (`reqwest`), secrets (the macOS Keychain), the store (SQLite in the
//! application data directory), time and randomness, runs the operation
//! queue in the background, and holds each account's push stream.

// Without this, release builds on Windows open an extra console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account_settings;
mod backend;
mod backfill;
mod calendar;
mod categories;
mod chrome;
mod collections;
mod commands;
mod conditions;
mod config;
mod connector;
mod contacts;
mod copy;
mod dav;
#[cfg(test)]
mod dev_server_account_settings_test;
#[cfg(test)]
mod dev_server_account_switch_test;
#[cfg(test)]
mod dev_server_accounts_test;
#[cfg(test)]
mod dev_server_attachments_test;
#[cfg(test)]
mod dev_server_auto_replies_test;
#[cfg(test)]
mod dev_server_backfill_test;
#[cfg(test)]
mod dev_server_calendar_test;
#[cfg(test)]
mod dev_server_changes_test;
#[cfg(test)]
mod dev_server_contacts_test;
#[cfg(test)]
mod dev_server_conversation_test;
#[cfg(test)]
mod dev_server_copy_folder_test;
#[cfg(test)]
mod dev_server_dav_pairing_test;
#[cfg(test)]
mod dev_server_dav_scheduling_test;
#[cfg(test)]
mod dev_server_dav_test;
#[cfg(test)]
mod dev_server_dav_write_test;
#[cfg(test)]
mod dev_server_directory_test;
#[cfg(test)]
mod dev_server_discovery_test;
#[cfg(test)]
mod dev_server_download_speed_test;
#[cfg(test)]
mod dev_server_files_test;
#[cfg(test)]
mod dev_server_folders_test;
#[cfg(test)]
mod dev_server_forward_pictures_test;
#[cfg(test)]
mod dev_server_gmail_labels_test;
#[cfg(test)]
mod dev_server_housekeeping_test;
#[cfg(test)]
mod dev_server_imap_bench_test;
#[cfg(test)]
mod dev_server_imap_compat_test;
#[cfg(test)]
mod dev_server_imap_quota_test;
#[cfg(test)]
mod dev_server_imap_rules_local_test;
#[cfg(test)]
mod dev_server_imap_sieve_test;
#[cfg(test)]
mod dev_server_imap_test;
#[cfg(test)]
mod dev_server_import_files_test;
#[cfg(test)]
mod dev_server_import_test;
#[cfg(test)]
mod dev_server_invitations_test;
#[cfg(test)]
mod dev_server_invite_update_test;
#[cfg(test)]
mod dev_server_password_test;
#[cfg(test)]
mod dev_server_pim_blobs_test;
#[cfg(test)]
mod dev_server_pop3_folders_test;
#[cfg(test)]
mod dev_server_pop3_rules_test;
#[cfg(test)]
mod dev_server_pop3_test;
#[cfg(test)]
mod dev_server_prefetch_test;
#[cfg(test)]
mod dev_server_push_pim_test;
#[cfg(test)]
mod dev_server_push_test;
#[cfg(test)]
mod dev_server_receipts_test;
#[cfg(test)]
mod dev_server_remote_images_test;
#[cfg(test)]
mod dev_server_rendering_test;
#[cfg(test)]
mod dev_server_report_test;
#[cfg(test)]
mod dev_server_rules_run_now_test;
#[cfg(test)]
mod dev_server_rules_test;
#[cfg(test)]
mod dev_server_send_later_test;
#[cfg(test)]
mod dev_server_send_test;
#[cfg(test)]
mod dev_server_sharing_test;
#[cfg(test)]
mod dev_server_signatures_test;
#[cfg(test)]
mod dev_server_snooze_pin_test;
#[cfg(test)]
mod dev_server_sync_cost_test;
#[cfg(test)]
mod dev_server_templates_test;
#[cfg(test)]
mod dev_server_test;
mod directory;
mod dns;
mod drag_out;
mod drop_in;
mod due;
mod eml;
mod exports;
mod files;
mod freshness;
mod held_invitations;
mod http;
mod imap_pool;
mod import;
mod import_pim;
mod logging;
mod mail;
mod menu;
mod native;
mod notices;
mod notify;
mod oauth;
mod oauth_sign_in;
mod office;
mod os_notify;
// Built everywhere for its tests; shown on Windows only.
mod outside;
#[cfg(test)]
mod perf_seed_account_test;
mod platform;
mod push;
mod quit;
#[cfg(target_os = "macos")]
mod quit_guard;
mod receipts;
#[cfg(target_os = "macos")]
mod relaunch;
mod reminders;
mod report;
mod rules_arrival;
mod runner;
mod search;
#[cfg(test)]
mod search_recording_test;
mod secrets;
mod sharing;
mod side_steps;
mod snooze;
mod subscription;
mod templates;
mod tray;
mod tray_menu;
mod tray_model;
mod unsubscribe;
mod updates;
mod upload;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod win_toast;
mod window_state;
mod windows;

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;
use tauri::Manager;

/// Returns the version of the core.
#[tauri::command]
fn core_version() -> String {
    nomailer_core::version().to_owned()
}

/// Why the shell could not open its data at start (D58).
enum StartError {
    /// The database was made by a newer version; its schema version.
    NewerData(usize),
    Other(String),
}

impl From<String> for StartError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// Where a newer release can be downloaded.
const LATEST_RELEASE: &str = "https://github.com/vnappmob/nomailer/releases/latest";

/// Tells the user why the app cannot start, instead of aborting without a
/// word (D58). The caller quits afterwards.
fn report_start_failure(error: &StartError) {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
    const DOWNLOAD: &str = "Download Latest Version";
    let dialog = MessageDialog::new().set_level(MessageLevel::Error);
    match error {
        StartError::NewerData(version) => {
            logging::error(
                "app",
                &format!("the database has schema {version}, newer than this version knows"),
            );
            let answer = dialog
                .set_title("NoMailer needs to be updated")
                .set_description(
                    "Your mail data was last opened by a newer version of NoMailer, so this \
                     version cannot open it. Install the latest version to continue; your \
                     data has not been changed.",
                )
                .set_buttons(MessageButtons::OkCancelCustom(
                    DOWNLOAD.to_owned(),
                    "Quit".to_owned(),
                ))
                .show();
            if answer == MessageDialogResult::Custom(DOWNLOAD.to_owned())
                && let Ok(url) = tauri::Url::parse(LATEST_RELEASE)
            {
                let _ = native::open_outside(&url);
            }
        }
        StartError::Other(message) => {
            logging::error("app", &format!("cannot start: {message}"));
            dialog
                .set_title("NoMailer could not start")
                .set_description(format!(
                    "{message}\n\nQuit and open NoMailer again. If this keeps happening, \
                     report the problem."
                ))
                .set_buttons(MessageButtons::OkCustom("Quit".to_owned()))
                .show();
        }
    }
}

fn open_app(handle: &tauri::AppHandle) -> Result<(mail::App, Receiver<()>), StartError> {
    let default_dir = handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("no application data directory: {e}"))?;
    let location = config::locate_from_env(default_dir);
    let dir = location.dir;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    handle.manage(window_state::WindowStates::load(&dir));
    logging::init(&dir);
    logging::info(
        "app",
        &format!("nomailer {} starting", env!("CARGO_PKG_VERSION")),
    );
    let path = dir.join("nomailer.sqlite3");
    if let Some(version) = SqliteStore::newer_schema(&path).map_err(|e| e.to_string())? {
        return Err(StartError::NewerData(version));
    }
    let store = SqliteStore::open(&path).map_err(|e| e.to_string())?;
    for account in store.accounts().unwrap_or_default() {
        logging::learn_account(&account);
    }
    let (wake, woken) = mpsc::channel();
    let app = mail::App {
        store,
        http: http::ReqwestHttp::new()?,
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: secrets::CachedSecrets::new(secrets::Keychain::new(&location.keychain_service)),
        settings: config::Settings::load(&dir),
        handle: std::sync::OnceLock::new(),
        imap_pools: imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    };
    Ok((app, woken))
}

fn main() {
    // Before anything of the app starts: this may be the reader of an Office file.
    if office::reader::run_if_asked() {
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(office::on_page_ended);
    let result = builder
        .on_window_event(drop_in::note)
        .plugin(tauri_plugin_notification::init())
        .plugin(updates::plugin())
        .plugin(native::plugin())
        .enable_macos_default_menu(false)
        .setup(|app| {
            // The data is opened before any window, so that a failure is told
            // in a message of its own rather than over an empty window.
            let (state, woken) = match open_app(app.handle()) {
                Ok(opened) => opened,
                Err(error) => {
                    report_start_failure(&error);
                    std::process::exit(1);
                }
            };
            if let Some(menu) = menu::menu(app.handle())? {
                app.set_menu(menu)?;
            }
            // The main window is described in `tauri.conf.json` with
            // `create: false` and built here, so that it gets the same
            // download handler ("Save Image…") and title bar as the windows
            // opened later.
            let painted = Arc::new(std::sync::atomic::AtomicBool::new(false));
            app.manage(window_state::MainPainted(Arc::clone(&painted)));
            if let Some(config) = app.config().app.windows.iter().find(|w| w.label == "main") {
                let min = (
                    config.min_width.unwrap_or(0.0),
                    config.min_height.unwrap_or(0.0),
                );
                // Built hidden and shown once the page has loaded, when the
                // launch splash of `index.html` is drawn, or at the UI's first
                // view (`window_ready`) if that comes first, so the window
                // never appears blank; the canvas colour covers any frame
                // before the page paints.
                let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?
                    .on_download(native::on_download)
                    .on_page_load(window_state::show_on_page_load(&painted))
                    .visible(false)
                    .background_color(chrome::canvas(false));
                let maximized = window_state::waits_for_maximized(
                    app.handle(),
                    "main",
                    window_state::Scope::Full,
                );
                let builder = window_state::restore(
                    app.handle(),
                    builder,
                    "main",
                    min,
                    window_state::Scope::Full,
                );
                let window = chrome::overlay(builder).build()?;
                if window.theme().is_ok_and(|t| t == tauri::Theme::Dark) {
                    let _ = window.set_background_color(Some(chrome::canvas(true)));
                }
                window_state::track(&window, "main", window_state::Scope::Full);
                // Closing hides the window while the tray icon is shown
                // (card ux-107, D102).
                tray::keep_running(&window);
                window_state::reveal(
                    &window,
                    window_state::Until {
                        maximized,
                        painted: Some(painted),
                    },
                );
            }
            let _ = state.handle.set(app.handle().clone());
            // A password change interrupted by a stop is finished before
            // anything connects (card ux-41, D51).
            tauri::async_runtime::block_on(account_settings::recover(&state.store, &state.secrets));
            // Subscription addresses are secrets the log must never show
            // (card l-01, D59).
            tauri::async_runtime::block_on(subscription::learn_addresses(&state));
            // Before anything syncs, so every notification of the run
            // takes the same path (card p2-39).
            os_notify::start(app.handle());
            let state = Arc::new(state);
            runner::start(Arc::clone(&state), woken);
            backfill::start(Arc::clone(&state));
            backfill::refold_search(Arc::clone(&state));
            let push = Arc::new(push::Push::new(Arc::clone(&state), app.handle().clone()));
            push.start_all();
            app.manage(Arc::clone(&state));
            // Asked now, not before the first notification, which a fresh
            // install may not reach for a long time (card ux-111).
            notify::ask_permission_if_wanted(&state);
            app.manage(push);
            app.manage(reminders::Announced::default());
            snooze::start(Arc::clone(&state));
            tray::start(app.handle(), Arc::clone(&state));
            // Quit in the Dock menu asks first, as Cmd+Q does (card ux-107).
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                if !quit_guard::install(move || quit::request(&handle)) {
                    logging::warn("app", "Quit in the Dock menu will not ask before quitting");
                }
            }
            reminders::start(app.handle().clone(), state);
            app.manage(Arc::new(import::Imports::default()));
            app.manage(Arc::new(eml::EmlFiles::default()));
            app.manage(drop_in::Dropped::default());
            app.manage(Arc::new(exports::Exports::default()));
            app.manage(updates::Pending::default());
            app.manage(office::Offices::default());
            // Copies of Office files that a crash left; not worth waiting for.
            std::thread::spawn(office::sweep);
            #[cfg(feature = "office-measure")]
            office::control::start(app.handle());
            Ok(())
        })
        .on_menu_event(|app, event| {
            // Tray menu clicks reach the same handler (card ux-107).
            let id = event.id().as_ref();
            if id.starts_with(tray_model::PREFIX) {
                tray::on_menu_event(app, id);
            } else {
                menu::on_menu_event(app, id);
            }
        })
        .invoke_handler(tauri::generate_handler![
            core_version,
            commands::list_accounts,
            commands::discover_server,
            commands::open_link,
            commands::open_mail_link,
            native::follow_frame_link,
            commands::open_mail_address,
            commands::create_address_draft,
            commands::add_account,
            subscription::preview_subscription,
            subscription::add_subscription,
            subscription::change_subscription_address,
            subscription::refresh_subscription,
            dav::discover_dav,
            dav::add_dav_account,
            dav::dav_sync_states,
            dav::set_dav_same_password,
            dav::set_dav_pairing,
            dav::change_dav_servers,
            dav::repair_dav,
            dav::sync_pim_on_open,
            commands::add_imap_account,
            commands::start_oauth_sign_in,
            commands::reopen_oauth_sign_in,
            commands::cancel_oauth_sign_in,
            commands::wait_oauth_sign_in,
            commands::finish_oauth_sign_in,
            commands::add_pop3_account,
            commands::remove_account,
            commands::get_notifications,
            commands::set_notifications,
            commands::rename_account,
            commands::set_account_order,
            commands::set_account_colour,
            commands::set_account_in_pane,
            commands::set_default_account,
            commands::get_privacy,
            commands::set_remote_images,
            commands::allow_images_from,
            commands::remove_allowed_sender,
            commands::allow_images_from_domain,
            commands::remove_allowed_domain,
            commands::get_notify_settings,
            commands::set_notify_folders,
            commands::set_dock_badge,
            commands::list_mailboxes,
            commands::list_emails,
            commands::list_conversations,
            commands::list_view_emails,
            commands::list_view_conversations,
            commands::list_conversation,
            commands::sync_account,
            commands::sync_due,
            commands::load_message,
            commands::list_identities,
            commands::create_draft,
            commands::create_reply,
            commands::load_draft,
            commands::save_draft,
            commands::send_draft,
            commands::move_draft,
            commands::discard_draft,
            commands::reopen_draft,
            commands::unschedule_draft,
            commands::delayed_send_limit,
            commands::account_quota,
            commands::retry_draft,
            commands::draft_for_email,
            commands::list_outbox,
            commands::set_read,
            commands::set_flagged,
            commands::move_email,
            commands::create_mailbox,
            commands::rename_mailbox,
            commands::move_mailbox,
            commands::folder_deletion,
            commands::delete_mailbox,
            commands::mark_mailbox_read,
            commands::empty_mailbox,
            commands::mark_junk,
            commands::unsubscribe,
            commands::block_sender,
            commands::unblock_sender,
            commands::delete_email,
            commands::move_conversation,
            commands::delete_conversation,
            commands::set_conversation_flagged,
            commands::destroy_email,
            commands::list_failed_changes,
            commands::dismiss_change,
            commands::retry_change,
            commands::update_password,
            commands::account_settings,
            commands::test_account_settings,
            commands::repair_account,
            commands::upload_local_folder,
            commands::upload_local_emails,
            commands::copy_folder_to_account,
            commands::local_mail_status,
            commands::remove_local_duplicates,
            commands::dismiss_dropped_changes,
            commands::change_account_settings,
            commands::search_local,
            commands::search_local_in,
            commands::search_server,
            commands::load_older,
            commands::focus_mailbox,
            commands::offline_mail,
            commands::set_body_policy,
            commands::set_download_speed,
            commands::save_attachment,
            commands::save_all_attachments,
            commands::attachment_data,
            commands::save_draft_attachment,
            office::open_office_file,
            office::office_name,
            office::office_open,
            office::office_read,
            office::office_save,
            office::office_link,
            office::office_open_link,
            office::office_close,
            commands::mute_conversation,
            commands::snooze_email,
            commands::unsnooze_email,
            commands::pin_email,
            contacts::contact_photos,
            commands::list_draft_attachments,
            commands::draft_attachment_data,
            commands::attach_files,
            commands::remove_attachment,
            commands::attach_image,
            commands::attach_pasted_file,
            commands::get_auto_replies,
            commands::set_auto_replies,
            commands::dismiss_auto_replies_failure,
            commands::preview_problem_report,
            commands::save_problem_report,
            commands::log_ui_error,
            commands::support_contact,
            commands::set_support_contact,
            commands::send_problem_report,
            tray::open_report_problem,
            commands::get_signature_state,
            commands::set_signature,
            templates::get_templates,
            templates::save_template,
            templates::delete_template,
            templates::dismiss_template_failure,
            templates::export_template,
            templates::import_templates,
            commands::dismiss_signature_failure,
            commands::get_rules,
            commands::set_rules,
            commands::dismiss_rules_failure,
            commands::count_rule_matches,
            commands::run_local_rules,
            commands::delete_kept_rules,
            commands::run_rule_now,
            contacts::list_address_books,
            sharing::folder_shares,
            sharing::collection_shares,
            sharing::share_folder,
            sharing::share_collection,
            sharing::search_principals,
            directory::directory_list,
            directory::refresh_directory,
            sharing::shared_with_me,
            contacts::list_contacts,
            contacts::get_contact,
            contacts::find_contact,
            contacts::create_contact,
            contacts::update_contact,
            contacts::delete_contact,
            contacts::create_group,
            contacts::rename_group,
            contacts::set_group_members,
            contacts::suggest_recipients,
            contacts::dismiss_suggestion,
            search::search_pim,
            contacts::contact_recent_mail,
            contacts::contact_upcoming_events,
            commands::import_pick_pst,
            commands::import_start,
            commands::import_jobs,
            commands::import_stop,
            commands::import_resume,
            commands::import_discard,
            commands::import_report,
            commands::import_pim_pick,
            commands::import_pim_preview,
            commands::import_pim_run,
            windows::open_settings,
            windows::settings_changed,
            windows::open_composer,
            windows::close_composer,
            windows::open_message,
            windows::close_message,
            windows::print_window,
            eml::eml_pick,
            eml::eml_open_path,
            drop_in::read_dropped_picture,
            drop_in::attach_dropped_file,
            eml::eml_render,
            eml::eml_attachment,
            eml::eml_save_copy,
            eml::eml_close,
            eml::eml_import,
            eml::save_eml,
            exports::export_contacts,
            exports::export_calendar,
            exports::export_mailbox,
            exports::cancel_export,
            drag_out::drag_messages,
            drag_out::drag_attachment,
            notices::open_licences,
            native::open_devtools,
            native::show_character_palette,
            menu::set_menu_state,
            window_state::window_ready,
            receipts::receipt_state,
            receipts::answer_receipt,
            receipts::report_summary,
            receipts::delivery_receipts,
            categories::set_category,
            categories::set_follow_up,
            categories::get_category_list,
            categories::set_category_list,
            reminders::list_reminders,
            reminders::dismiss_reminders,
            reminders::snooze_reminders,
            reminders::open_reminder_item,
            reminders::show_reminders,
            calendar::set_calendar_color,
            collections::create_collection,
            collections::refused_creates,
            collections::retry_create_collection,
            calendar::list_calendars,
            calendar::list_occurrences,
            calendar::load_event,
            calendar::event_attachment_data,
            calendar::save_event_attachment,
            calendar::create_event,
            calendar::update_event,
            calendar::move_event,
            calendar::delete_event,
            calendar::load_invitation,
            calendar::respond_invitation,
            calendar::respond_event,
            calendar::list_refused_pim_changes,
            calendar::dismiss_refused_pim_change,
            calendar::propose_time,
            calendar::lookup_availability,
            updates::get_update_state,
            updates::set_update_channel,
            updates::check_for_update,
            updates::install_update,
            tray::get_tray_settings,
            tray::set_tray_settings,
            tray::set_tray_status,
        ])
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|handle, event| {
            // A click on the Dock icon brings back the main window, which
            // is hidden while the tray keeps the app running (card ux-107).
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                tray::show_main(handle);
            }
            // Windows that are still open when the app quits are not closed
            // one by one, so their state is written here as well.
            if matches!(
                event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) && let Some(states) = handle.try_state::<window_state::WindowStates>()
            {
                states.flush();
            }
            // Their readers and copies go as well (card ux-142).
            if matches!(event, tauri::RunEvent::Exit)
                && let Some(offices) = handle.try_state::<office::Offices>()
            {
                offices.close_all();
            }
        }),
        Err(error) => {
            eprintln!("NoMailer could not start: {error}");
            std::process::exit(1);
        }
    }
}
