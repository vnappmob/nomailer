//! Holds back AppKit's own quit on macOS so the app can ask first (card
//! ux-107, D102; architecture document, "Tray").
//!
//! Quit in the Dock menu, and any other request to quit sent to the app as
//! an Apple event, ends in `-[NSApplication terminate:]`, which asks the
//! application delegate `applicationShouldTerminate:` before it quits. Tao's
//! delegate does not implement it, so before this card the app quit at
//! once. This module adds the method to the delegate's class: a quit the
//! system asks for (log out, restart, shut down, told by the quit event's
//! reason) goes ahead at once; any other is cancelled and handed to a
//! callback, which asks the user and quits through Tauri, a path that does
//! not come back here.
//!
//! The workspace denies `unsafe_code`; it is allowed in this module, with
//! each use saying why it is sound, because adding a method to an
//! Objective-C class and sending AppKit messages cannot be done without it.

#![allow(unsafe_code)]

use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, msg_send, sel};

/// `NSTerminateCancel` and `NSTerminateNow` (`NSApplicationTerminateReply`).
pub const TERMINATE_CANCEL: usize = 0;
pub const TERMINATE_NOW: usize = 1;

/// `keyAEQuitReason`, the attribute of a quit event that says why it came.
const KEY_QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
/// The reasons the system gives: `kAELogOut`, `kAEReallyLogOut`,
/// `kAEShowRestartDialog`, `kAEShowShutdownDialog`, `kAERestart`,
/// `kAEShutDown`.
const SYSTEM_REASONS: [u32; 6] = [
    u32::from_be_bytes(*b"logo"),
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"rrst"),
    u32::from_be_bytes(*b"rsdn"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"shut"),
];

type Callback = Box<dyn Fn() + Send + Sync>;

/// What a quit the user asked for runs instead of quitting.
static ON_QUIT: OnceLock<Callback> = OnceLock::new();

/// Adds `applicationShouldTerminate:` to the application delegate's class;
/// `on_quit` runs on the main thread for each quit the user asks for, and
/// must not block. Returns false when there is no delegate or its class
/// already decides (then quits go ahead as before). Call once, on the main
/// thread, after the app has launched.
pub fn install(on_quit: impl Fn() + Send + Sync + 'static) -> bool {
    if ON_QUIT.set(Box::new(on_quit)).is_err() {
        return false;
    }
    // SAFETY: `sharedApplication` and `delegate` are plain getters; the
    // caller is on the main thread.
    let delegate: Option<Retained<AnyObject>> = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        msg_send![&*app, delegate]
    };
    let Some(delegate) = delegate else {
        return false;
    };
    let class: &AnyClass = delegate.class();
    type Method = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;
    let method: Method = should_terminate;
    // SAFETY: the function has the C signature of
    // `-(NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender`,
    // matching the type encoding "Q@:@" (NSUInteger; self, _cmd, an object).
    // `class_addMethod` only adds the method when the class does not
    // implement it itself.
    let added: Bool = unsafe {
        let imp: Imp = std::mem::transmute::<Method, Imp>(method);
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        )
    };
    added.as_bool()
}

/// The added `applicationShouldTerminate:`.
unsafe extern "C-unwind" fn should_terminate(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> usize {
    if system_quit() {
        return TERMINATE_NOW;
    }
    match ON_QUIT.get() {
        Some(on_quit) => {
            on_quit();
            TERMINATE_CANCEL
        }
        None => TERMINATE_NOW,
    }
}

/// Whether the Apple event being handled is a quit the system asked for.
/// Cmd+Q in the app menu sends no event; Quit in the Dock menu sends one
/// with no reason.
fn system_quit() -> bool {
    // SAFETY: plain getters of Foundation's shared Apple event manager; the
    // current event is nil outside an event handler.
    let event: Option<Retained<AnyObject>> = unsafe {
        let manager: Retained<AnyObject> =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        msg_send![&*manager, currentAppleEvent]
    };
    event.is_some_and(|e| is_system_reason(&e))
}

/// Whether an `NSAppleEventDescriptor` quit event carries one of the
/// system's reasons.
pub fn is_system_reason(event: &AnyObject) -> bool {
    // SAFETY: `event` is an `NSAppleEventDescriptor`;
    // `attributeDescriptorForKeyword:` takes an `AEKeyword` (a 32-bit code)
    // and returns a descriptor or nil, whose `enumCodeValue` and
    // `typeCodeValue` return 32-bit codes (0 when it cannot be read so).
    unsafe {
        let reason: Option<Retained<AnyObject>> =
            msg_send![event, attributeDescriptorForKeyword: KEY_QUIT_REASON];
        let Some(reason) = reason else {
            return false;
        };
        let as_enum: u32 = msg_send![&*reason, enumCodeValue];
        let as_type: u32 = msg_send![&*reason, typeCodeValue];
        SYSTEM_REASONS.contains(&as_enum) || SYSTEM_REASONS.contains(&as_type)
    }
}
