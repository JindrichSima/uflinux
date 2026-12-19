//! One short-lived, unprivileged process per device operation.
mod audio;
mod gatt;
mod hid;
mod huami;
use serde::Deserialize;
use settings_core::{BluetoothControl as Control, BluetoothControlError as Failure};
use std::io::Read;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize, Default)]
struct Request {
    v: u8,
    op: String,
    profile: String,
    address: String,
    device: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    legacy_buds: Option<bool>,
    #[serde(default)]
    model_id: Option<u16>,
    #[serde(default)]
    remember: bool,
    #[serde(default)]
    source: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    value: String,
}
fn control(id: &str, label: &str, value: &str, options: &[&str]) -> Control {
    Control {
        id: id.into(),
        label: label.into(),
        value: value.into(),
        quick: !options.is_empty(),
        style: None,
        choices: options.iter().map(|s| s.to_string()).collect(),
    }
}
fn info(id: &str, label: &str, value: impl ToString) -> Control {
    control(id, label, &value.to_string(), &[])
}
/// Flags a label or value the Settings window translates when it draws the
/// control; the daemon itself only ships the English text.
pub(crate) const fn mark(text: &'static str) -> &'static str {
    text
}
fn main() -> Result<()> {
    let result = execute();
    if let Err(err) = &result
        && let Some(code) = err.downcast_ref::<Failure>()
    {
        serde_json::to_writer(std::io::stdout(), code)?;
    }
    result
}
fn execute() -> Result<()> {
    let request: Request = serde_json::from_reader(std::io::stdin().take(16384))?;
    if request.v != 1
        || !matches!(
            request.op.as_str(),
            "set" | "probe" | "notify" | "unlock" | "activity"
        )
    {
        return Err(crate::mark("Unknown request").into());
    }
    settings_core::validate::bluetooth_device(&request.device)?;
    let controls = match request.profile.as_str() {
        "magic" | "logitech" | "zmk" | "playstation" | "xbox" | "gamepad" | "nintendo" => {
            hid::execute(&request)?
        }
        "fairbuds" | "pinetime" | "band" | "casio" | "swr12" | "withings" | "garmin" | "polar"
        | "qcy" | "huami" | "fossil" | "bw" | "charge" => gatt::execute(&request)?,
        _ => audio::execute(&request)?,
    };
    serde_json::to_writer(std::io::stdout(), &controls)?;
    Ok(())
}
