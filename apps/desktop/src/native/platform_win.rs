//! WebView2 settings on Windows: the default context menu filtered to
//! editing and link items, and the browser's own keys (reload, find, print,
//! zoom, history, developer tools), swipe navigation and pinch zoom off.
//! It also reports the navigations of frames and the requests for new
//! windows to the navigation policy (card ux-102): `NavigationStarting`,
//! which the policy is otherwise applied through, is raised for the main
//! frame only, so without this a link in a message frame is not decided by
//! the shell.
//!
//! WebView2 is reached through its COM interfaces, whose methods are all
//! `unsafe` in the bindings; the workspace denies `unsafe_code`, so it is
//! allowed here alone, with the reason at each use.
//!
//! The link handling is checked in a real WebView2 window by
//! `tests/shell_win.rs`. Unverified: the context menu filter and the
//! switched-off settings have not been checked on a running Windows.
#![allow(unsafe_code)]

use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    ICoreWebView2_11, ICoreWebView2ContextMenuItemCollection, ICoreWebView2Controller,
    ICoreWebView2Settings3, ICoreWebView2Settings5, ICoreWebView2Settings6,
};
use webview2_com::{
    ContextMenuRequestedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, take_pwstr,
};
use windows::core::{BOOL, Interface, PWSTR};

use super::{MenuItem, stray_separators, win_menu_item};
use crate::logging;

/// Applies the settings to one webview; failures are logged, and the UI's
/// own handlers still cover the context menu on chrome. `navigate` is asked
/// about an address a frame is about to load, or a new window is requested
/// for, with whether the user acted; false refuses it.
pub fn install(
    controller: &ICoreWebView2Controller,
    navigate: impl Fn(&str, bool) -> bool + 'static,
) {
    if let Err(error) = watch_links(controller, Rc::new(navigate)) {
        logging::warn("app", &format!("cannot watch links in WebView2: {error}"));
    }
    if let Err(error) = try_install(controller) {
        logging::warn("app", &format!("cannot configure WebView2: {error}"));
    }
}

/// The caller's decision: the address, and whether the user acted.
type Navigate = Rc<dyn Fn(&str, bool) -> bool>;

fn watch_links(
    controller: &ICoreWebView2Controller,
    navigate: Navigate,
) -> windows::core::Result<()> {
    // SAFETY: as in `try_install`; the handlers run on the same thread, and
    // each string returned by WebView2 is taken (and freed) once.
    unsafe {
        let webview = controller.CoreWebView2()?;
        let mut token = Default::default();
        let ask = navigate.clone();
        webview.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let mut user = BOOL::default();
                args.IsUserInitiated(&mut user)?;
                if !ask(&take_pwstr(uri), user.as_bool()) {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        // A link opened in a new tab or window (modifier or middle click).
        // There is none: the address goes through the same policy. wry's own
        // handler marks the request handled too.
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetHandled(true)?;
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let mut user = BOOL::default();
                args.IsUserInitiated(&mut user)?;
                navigate(&take_pwstr(uri), user.as_bool());
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn try_install(controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    // SAFETY: the controller is the live one Tauri created for this webview;
    // the calls are made on the thread that owns it (Tauri's `with_webview`
    // runs on the main thread), and each interface is obtained by `cast`,
    // which checks that the runtime supports it.
    unsafe {
        let webview = controller.CoreWebView2()?;
        let settings = webview.Settings()?;
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
            settings.SetIsPinchZoomEnabled(false)?;
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
            settings.SetIsSwipeNavigationEnabled(false)?;
        }
        let webview = webview.cast::<ICoreWebView2_11>()?;
        let mut token = Default::default();
        webview.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                filter(&args.MenuItems()?)
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn filter(items: &ICoreWebView2ContextMenuItemCollection) -> windows::core::Result<()> {
    // SAFETY: called by WebView2 on its thread with the menu it is about to
    // show; items are read and removed by index within the collection's count.
    unsafe {
        let mut count = 0u32;
        items.Count(&mut count)?;
        for index in (0..count).rev() {
            let item = items.GetValueAtIndex(index)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            item.Kind(&mut kind)?;
            if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                continue;
            }
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            if win_menu_item(&take_pwstr(name)) == MenuItem::Remove {
                items.RemoveValueAtIndex(index)?;
            }
        }
        items.Count(&mut count)?;
        let mut separators = Vec::new();
        for index in 0..count {
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            items.GetValueAtIndex(index)?.Kind(&mut kind)?;
            separators.push(kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR);
        }
        for index in stray_separators(&separators).into_iter().rev() {
            if let Ok(index) = u32::try_from(index) {
                items.RemoveValueAtIndex(index)?;
            }
        }
    }
    Ok(())
}
