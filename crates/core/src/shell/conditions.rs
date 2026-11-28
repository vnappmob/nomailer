//! The power and network conditions the background work of the shell
//! depends on (D49, "Throttling"). The shell reads them from the platform;
//! the core decides what they mean ([`crate::prefetch::pace`]).

/// What the platform says about power and the network, read before every
/// background step. `None` when the platform cannot tell, which counts as
/// "no".
pub trait BackgroundConditions {
    /// Low Power Mode (macOS) or battery saver (Windows) is on.
    fn low_power(&self) -> Option<bool>;
    /// The computer runs on battery.
    fn on_battery(&self) -> Option<bool>;
    /// The network asks apps to use less data (macOS Low Data Mode).
    fn constrained_network(&self) -> Option<bool>;
    /// The network is metered or expensive, for example a phone hotspot.
    fn expensive_network(&self) -> Option<bool>;
}

/// Conditions of a platform that cannot tell any of them: nothing pauses.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnknownConditions;

impl BackgroundConditions for UnknownConditions {
    fn low_power(&self) -> Option<bool> {
        None
    }
    fn on_battery(&self) -> Option<bool> {
        None
    }
    fn constrained_network(&self) -> Option<bool> {
        None
    }
    fn expensive_network(&self) -> Option<bool> {
        None
    }
}
