//! Filters the context menu WKWebView builds, on macOS, and notes what
//! started a navigation (below, "What started a navigation").
//!
//! WKWebView has no setting for its context menu. AppKit calls
//! `-[NSView willOpenMenu:withEvent:]` on the view just before a context menu
//! opens, with the final menu, for the page and for every frame in it,
//! including the sandboxed message frame where no script can run. The
//! webview class wry defines (`WryWebView`, a subclass of `WKWebView`) does
//! not implement that method, so this module adds it to that subclass once:
//! it removes the items [`super::mac_menu_item`] rejects, retitles the rest
//! where needed, tidies separators, and then calls `WKWebView`'s own
//! implementation.
//!
//! The workspace denies `unsafe_code`; it is allowed in this module, with
//! the reason at each use, and otherwise only in the macOS part of
//! `conditions.rs` (card ux-35) and in `quit_guard.rs` (card ux-107).
#![allow(unsafe_code)]

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::NSString;

use super::{MenuItem, mac_menu_item, stray_separators};
use crate::logging;

/// `WKWebView`, the class whose implementation the added method calls on.
static SUPERCLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();

/// Adds the menu filter to the class of `webview` (a `WKWebView` pointer
/// from Tauri's `PlatformWebview::inner`). Called for every webview; only the
/// first call changes the class.
pub fn install(webview: *mut c_void) {
    if webview.is_null() {
        return;
    }
    // SAFETY: Tauri passes the live `WKWebView` of a webview it has just
    // created, on the main thread, for the duration of this call.
    let object: &AnyObject = unsafe { &*webview.cast::<AnyObject>() };
    note_navigations(object);
    // The instance's class at run time can be a subclass that key-value
    // observing created (`NSKVONotifying_…`), not wry's class itself; the
    // method goes on the class directly below `WKWebView`.
    let mut class = object.class();
    while let Some(superclass) = class.superclass()
        && superclass.name() != c"WKWebView"
    {
        class = superclass;
    }
    let mut added = None;
    let superclass = SUPERCLASS.get_or_init(|| {
        let superclass = class.superclass();
        if superclass.map(AnyClass::name) != Some(c"WKWebView") {
            return None;
        }
        let selector = sel!(willOpenMenu:withEvent:);
        type Method =
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);
        let method: Method = will_open_menu;
        // SAFETY: the function has the C signature of
        // `-(void)willOpenMenu:(NSMenu *)menu withEvent:(NSEvent *)event`,
        // matching the type encoding "v@:@@" (void; self, _cmd, two objects).
        // `class_addMethod` only adds the method when the class does not
        // implement it itself, and it is called once.
        let ok = unsafe {
            let imp: Imp = std::mem::transmute::<Method, Imp>(method);
            objc2::ffi::class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                selector,
                imp,
                c"v@:@@".as_ptr(),
            )
        };
        added = Some(ok.as_bool());
        superclass
    });
    match (superclass, added) {
        (None, _) => logging::warn(
            "app",
            "the webview is not a WKWebView subclass; the context menu is not filtered",
        ),
        (Some(_), Some(false)) => logging::warn(
            "app",
            "the webview class already filters its menu; the context menu is not filtered",
        ),
        _ => {}
    }
}

/// The added `willOpenMenu:withEvent:`.
unsafe extern "C-unwind" fn will_open_menu(
    this: *mut AnyObject,
    _cmd: Sel,
    menu: *mut AnyObject,
    event: *mut AnyObject,
) {
    // SAFETY: AppKit calls this on the main thread with a valid receiver and
    // menu; the event may be nil.
    if let Some(menu) = unsafe { menu.as_ref() } {
        filter(menu);
    }
    let (Some(Some(superclass)), Some(this)) = (SUPERCLASS.get(), unsafe { this.as_ref() }) else {
        return;
    };
    // SAFETY: `this` is a `WryWebView`, whose superclass `WKWebView`
    // implements `willOpenMenu:withEvent:` (an `NSView` method) with this
    // signature.
    unsafe {
        let _: () = msg_send![super(this, *superclass), willOpenMenu: menu, withEvent: event];
    }
}

/// Removes, retitles and tidies the items of an `NSMenu`.
fn filter(menu: &AnyObject) {
    // SAFETY (for every message below): `menu` is an `NSMenu` and its items
    // are `NSMenuItem`s; the selectors are public AppKit API with these
    // return types, called on the main thread while the menu is not shown.
    unsafe {
        let count: isize = msg_send![menu, numberOfItems];
        for index in (0..count).rev() {
            let item: *mut AnyObject = msg_send![menu, itemAtIndex: index];
            let Some(item) = item.as_ref() else { continue };
            let separator: bool = msg_send![item, isSeparatorItem];
            if separator {
                continue;
            }
            let identifier: Option<Retained<NSString>> = msg_send![item, identifier];
            let action: Option<Sel> = msg_send![item, action];
            let tag: isize = msg_send![item, tag];
            let identifier = identifier.map(|id| id.to_string());
            let action = action.map(|a| a.name().to_string_lossy().into_owned());
            match mac_menu_item(identifier.as_deref(), action.as_deref(), tag) {
                MenuItem::Keep => {}
                MenuItem::Retitle(title) => {
                    let title = NSString::from_str(title);
                    let _: () = msg_send![item, setTitle: &*title];
                }
                MenuItem::Remove => {
                    let _: () = msg_send![menu, removeItemAtIndex: index];
                }
            }
            if cfg!(debug_assertions) {
                // Identifiers and selectors only; titles can hold selected text.
                logging::info(
                    "app",
                    &format!("context menu item {identifier:?} {action:?} {tag}"),
                );
            }
        }
        let count: isize = msg_send![menu, numberOfItems];
        let mut separators = Vec::new();
        for index in 0..count {
            let item: *mut AnyObject = msg_send![menu, itemAtIndex: index];
            let separator: bool = match item.as_ref() {
                Some(item) => msg_send![item, isSeparatorItem],
                None => false,
            };
            separators.push(separator);
        }
        for index in stray_separators(&separators).into_iter().rev() {
            let Ok(index) = isize::try_from(index) else {
                continue;
            };
            let _: () = msg_send![menu, removeItemAtIndex: index];
        }
    }
}

// ---- what started a navigation ---------------------------------------------

/// `webView:decidePolicyForNavigationAction:decisionHandler:`.
type DecidePolicy = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
    *mut AnyObject,
);

/// wry's own method, which [`decide_policy`] calls; `None` when it could not
/// be replaced.
static DECIDE_POLICY: OnceLock<Option<DecidePolicy>> = OnceLock::new();

thread_local! {
    /// Set while wry decides a navigation the app's page started or the user
    /// clicked. WebKit calls the delegate on the main thread only.
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the navigation being decided was started by the app's own page or
/// by a click on a link. wry hands the policy only the address. False when it
/// is not known, so a frame then starts nothing.
pub fn asked() -> bool {
    ASKED.get()
}

/// Puts [`decide_policy`] in front of the method of wry's navigation
/// delegate, once for the class.
fn note_navigations(webview: &AnyObject) {
    let mut failed = false;
    DECIDE_POLICY.get_or_init(|| {
        // SAFETY: `navigationDelegate` is public WebKit API returning an
        // object or nil, on the main thread.
        let delegate: Option<Retained<AnyObject>> =
            unsafe { msg_send![webview, navigationDelegate] };
        let original = delegate.and_then(|delegate| {
            let selector = sel!(webView:decidePolicyForNavigationAction:decisionHandler:);
            let method = delegate.class().instance_method(selector)?;
            let replacement: DecidePolicy = decide_policy;
            // SAFETY: both functions have the C signature of the delegate
            // method (void; self, _cmd, three object pointers, the last one
            // a block). The replacement calls the original with the same
            // arguments.
            unsafe {
                let replacement: Imp = std::mem::transmute::<DecidePolicy, Imp>(replacement);
                let original = method.set_implementation(replacement);
                Some(std::mem::transmute::<Imp, DecidePolicy>(original))
            }
        });
        failed = original.is_none();
        original
    });
    if failed {
        logging::warn(
            "app",
            "the navigation delegate is unknown; email addresses in HTML messages do not open",
        );
    }
}

/// Notes what started the navigation, then lets wry decide.
unsafe extern "C-unwind" fn decide_policy(
    this: *mut AnyObject,
    cmd: Sel,
    webview: *mut AnyObject,
    action: *mut AnyObject,
    handler: *mut AnyObject,
) {
    /// `WKNavigationTypeLinkActivated`.
    const LINK_ACTIVATED: isize = 0;
    // SAFETY: WebKit passes a live `WKNavigationAction`; `navigationType`
    // (an `NSInteger`), `sourceFrame` and `isMainFrame` are public API. The
    // source frame is read as nullable, whatever the header says.
    let asked = unsafe {
        action.as_ref().is_some_and(|action| {
            let kind: isize = msg_send![action, navigationType];
            let source: *mut AnyObject = msg_send![action, sourceFrame];
            let page = source.as_ref().is_some_and(|frame| {
                let main: bool = msg_send![frame, isMainFrame];
                main
            });
            page || kind == LINK_ACTIVATED
        })
    };
    ASKED.set(asked);
    // Always set: this function is installed only with the original at hand,
    // on the thread that also runs it.
    if let Some(Some(original)) = DECIDE_POLICY.get() {
        // SAFETY: the original method with the arguments it was called with.
        unsafe { original(this, cmd, webview, action, handler) };
    }
    ASKED.set(false);
}
