mod audio;
mod bluetooth;
mod capture;
mod devices;
mod display;
use settings_core::connman as network;
mod nvidia;
mod printing;
mod rdp;
mod session;
use settings_core::vpn;

pub use session::{Session, run_headless};

/// Flags a message the service returns to the interface, which translates it when it shows
/// it; the daemon itself only ships the English text. Extraction only, it returns its argument.
pub const fn mark(text: &str) -> &str {
    text
}
