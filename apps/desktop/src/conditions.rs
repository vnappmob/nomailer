//! The power and network conditions the background download depends on
//! (card ux-35, D49, "Throttling"): the shell's `BackgroundConditions`.
//!
//! On macOS: Low Power Mode from `NSProcessInfo.isLowPowerModeEnabled`
//! (macOS 12 and later; unknown before), the power source from IOKit's
//! `IOPSGetProvidingPowerSourceType`, and constrained (Low Data Mode) and
//! expensive networks from a Network framework path monitor. Elsewhere every
//! condition is unknown, so nothing pauses.

use nomailer_core::shell::BackgroundConditions;

/// The conditions of this computer, read when asked.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemConditions;

/// Starts watching the network, so the first background step already knows
/// it. Called once at start-up; does nothing where the platform cannot tell.
pub fn start() {
    #[cfg(target_os = "macos")]
    mac::start_network_monitor();
}

impl BackgroundConditions for SystemConditions {
    fn low_power(&self) -> Option<bool> {
        #[cfg(target_os = "macos")]
        return mac::low_power();
        #[cfg(not(target_os = "macos"))]
        return None;
    }

    fn on_battery(&self) -> Option<bool> {
        #[cfg(target_os = "macos")]
        return mac::on_battery();
        #[cfg(not(target_os = "macos"))]
        return None;
    }

    fn constrained_network(&self) -> Option<bool> {
        #[cfg(target_os = "macos")]
        return mac::network().map(|(constrained, _)| constrained);
        #[cfg(not(target_os = "macos"))]
        return None;
    }

    fn expensive_network(&self) -> Option<bool> {
        #[cfg(target_os = "macos")]
        return mac::network().map(|(_, expensive)| expensive);
        #[cfg(not(target_os = "macos"))]
        return None;
    }
}

/// The macOS calls. The workspace denies `unsafe_code`; it is allowed in this
/// module, with the reason at each use, because these are C and Objective-C
/// APIs.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Once;
    use std::sync::atomic::{AtomicU8, Ordering};

    use block2::RcBlock;
    use objc2::runtime::NSObjectProtocol;
    use objc2::sel;
    use objc2_foundation::NSProcessInfo;

    /// `QOS_CLASS_UTILITY` of `<sys/qos.h>`.
    const QOS_CLASS_UTILITY: isize = 0x11;
    /// `kCFStringEncodingUTF8`.
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(
            monitor: *mut c_void,
            handler: &block2::Block<dyn Fn(*mut c_void)>,
        );
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
    }

    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *const c_void;
        fn IOPSGetProvidingPowerSourceType(snapshot: *const c_void) -> *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> bool;
    }

    /// 0 unknown, 1 no, 2 yes; written by the path monitor's handler.
    static CONSTRAINED: AtomicU8 = AtomicU8::new(0);
    static EXPENSIVE: AtomicU8 = AtomicU8::new(0);
    static STARTED: Once = Once::new();

    pub fn start_network_monitor() {
        STARTED.call_once(|| {
            let handler = RcBlock::new(|path: *mut c_void| {
                if path.is_null() {
                    return;
                }
                // SAFETY: the monitor calls the handler with a valid path
                // object that it keeps alive for the duration of the call.
                let (constrained, expensive) =
                    unsafe { (nw_path_is_constrained(path), nw_path_is_expensive(path)) };
                CONSTRAINED.store(1 + u8::from(constrained), Ordering::Relaxed);
                EXPENSIVE.store(1 + u8::from(expensive), Ordering::Relaxed);
            });
            // SAFETY: plain C calls on a monitor created here and checked for
            // NULL. The global queue lives for the whole process. The monitor
            // copies the handler block; the block and the monitor are kept for
            // the life of the app (never cancelled), so neither is released
            // while the monitor may call the handler. The handler only stores
            // atomics, so running on any thread of the queue is sound.
            unsafe {
                let monitor = nw_path_monitor_create();
                if monitor.is_null() {
                    return;
                }
                nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(QOS_CLASS_UTILITY, 0));
                nw_path_monitor_set_update_handler(monitor, &handler);
                nw_path_monitor_start(monitor);
            }
            std::mem::forget(handler);
        });
    }

    pub fn network() -> Option<(bool, bool)> {
        let read = |a: &AtomicU8| match a.load(Ordering::Relaxed) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        Some((read(&CONSTRAINED)?, read(&EXPENSIVE)?))
    }

    pub fn low_power() -> Option<bool> {
        let info = NSProcessInfo::processInfo();
        // The property exists from macOS 12; the app runs from macOS 11.
        if !info.respondsToSelector(sel!(isLowPowerModeEnabled)) {
            return None;
        }
        Some(info.isLowPowerModeEnabled())
    }

    pub fn on_battery() -> Option<bool> {
        // SAFETY: `IOPSCopyPowerSourcesInfo` returns an owned snapshot or
        // NULL; it is released once below. The type string it gives is owned
        // by the snapshot (not released here) and read before the snapshot
        // is released, into a buffer of the size given.
        unsafe {
            let snapshot = IOPSCopyPowerSourcesInfo();
            if snapshot.is_null() {
                return None;
            }
            let kind = IOPSGetProvidingPowerSourceType(snapshot);
            let mut buffer = [0 as c_char; 64];
            let ok = !kind.is_null()
                && CFStringGetCString(kind, buffer.as_mut_ptr(), buffer.len() as isize, UTF8);
            CFRelease(snapshot);
            if !ok {
                return None;
            }
            // kIOPMBatteryPowerKey; "AC Power" and "UPS Power" are not.
            Some(CStr::from_ptr(buffer.as_ptr()).to_bytes() == b"Battery Power")
        }
    }
}
