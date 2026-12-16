//! Reads user preferences from the desktop Settings service over D-Bus.
//!
//! The chooser reads once at startup and again when the user confirms.
//! If the service is unreachable, ask for a region before capturing anything.
use settings_core::{CaptureTarget, ScreenCapture, Snapshot};

const CALL_TIMEOUT_MS: i32 = 2000;

pub fn load() -> ScreenCapture {
    state()
        .ok()
        .and_then(|json| serde_json::from_str::<Snapshot>(&json).ok())
        .map(|snapshot| snapshot.screen_capture)
        .unwrap_or_else(|| ScreenCapture {
            target: CaptureTarget::Area,
            ..ScreenCapture::default()
        })
}

fn state() -> settings_core::Result<String> {
    let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|error| error.to_string())?;
    let reply = connection
        .call_sync(
            Some(settings_core::SESSION_NAME),
            settings_core::SESSION_PATH,
            settings_core::SESSION_NAME,
            "GetCachedState",
            Option::<&glib::Variant>::None,
            // D-Bus wraps even a single return value in a tuple (s).
            None,
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .map_err(|error| error.to_string())?;
    reply
        .get::<(String,)>()
        .map(|(json,)| json)
        .ok_or_else(|| crate::tr("Bad GetState reply"))
}
