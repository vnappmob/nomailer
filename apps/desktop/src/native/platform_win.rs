//! WebView2 settings on Windows: the default context menu filtered to
//! editing and link items, and the browser's own keys (reload, find, print,
//! zoom, history, developer tools), swipe navigation and pinch zoom off.
//!
//! WebView2 is reached through its COM interfaces, whose methods are all
//! `unsafe` in the bindings; the workspace denies `unsafe_code`, so it is
//! allowed here alone, with the reason at each use.
//!
//! Unverified: this module is checked by the compiler for the Windows target
//! only; it has not run on Windows.
#![allow(unsafe_code)]

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    ICoreWebView2_11, ICoreWebView2ContextMenuItemCollection, ICoreWebView2Controller,
    ICoreWebView2Settings3, ICoreWebView2Settings5, ICoreWebView2Settings6,
};
use webview2_com::{ContextMenuRequestedEventHandler, take_pwstr};
use windows::core::{Interface, PWSTR};

use super::{MenuItem, stray_separators, win_menu_item};
use crate::logging;

/// Applies the settings to one webview; failures are logged, and the UI's
/// own handlers still cover the context menu on chrome.
pub fn install(controller: &ICoreWebView2Controller) {
    if let Err(error) = try_install(controller) {
        logging::warn("app", &format!("cannot configure WebView2: {error}"));
    }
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
