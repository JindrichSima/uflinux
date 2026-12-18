//! Reads user preferences from the desktop Settings service over D-Bus.
//!
//! The chooser reads once at startup and again when the user confirms.
//! If the service is unreachable, ask for a region before capturing anything.
use settings_core::{CaptureCapabilities, CaptureTarget, ScreenCapture, Snapshot};

const CALL_TIMEOUT_MS: i32 = 2000;

pub fn load() -> ScreenCapture {
    snapshot()
        .map(|snapshot| snapshot.screen_capture)
        .unwrap_or_else(|| ScreenCapture {
            target: CaptureTarget::Area,
            ..ScreenCapture::default()
        })
}

pub async fn recording_capabilities() -> CaptureCapabilities {
    let request = serde_json::to_string(&settings_core::Action::ScreenCaptureCapabilities {})
        .expect("capture capability request");
    settings_core::bus::session_with_timeout("Execute", Some(&request), CALL_TIMEOUT_MS)
        .await
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn snapshot() -> Option<Snapshot> {
    state()
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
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
