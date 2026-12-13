//! Presentation data shared by the shell, Settings and the Bluetooth service.
use crate::{BluetoothControl, BluetoothDevice};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ControlStyle {
    pub kind: String,
    pub group: String,
    pub order: i16,
    pub unit: String,
    pub range: Option<[i32; 3]>,
    pub charging: Option<bool>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DevicePreferences {
    pub favorite: bool,
    pub threshold: Option<u8>,
    pub quick: Option<Vec<String>>,
    pub last_seen: u64,
    pub power: Option<crate::PowerProfile>,
    pub volume: Option<u8>,
    pub auto_connect: bool,
    pub output: bool,
    pub pause: bool,
    pub step_history: bool,
    pub sensor_history: bool,
    pub sync_folder: Option<String>,
    pub presets: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    pub on_connect: String,
    pub route_apps: Vec<String>,
    pub app_presets: std::collections::BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct BatteryPart {
    pub id: String,
    pub label: String,
    pub percent: u8,
    pub charging: Option<bool>,
}
impl BluetoothControl {
    pub fn preset_value(&self, value: &str) -> bool {
        self.style.as_ref().is_none_or(|s| s.kind != "action")
            && self.choices.len() > 1
            && self.choices.contains(&self.value)
            && self.choices.iter().any(|v| v == value)
            && !matches!(
                self.id.as_str(),
                "find"
                    | "fit"
                    | "auth"
                    | "alerts"
                    | "vibrate"
                    | "clock"
                    | "center_sticks"
                    | "resistance"
                    | "lightbar"
            )
    }
    pub fn battery_part(&self) -> Option<BatteryPart> {
        if !self.choices.is_empty()
            || !(self.style.as_ref().is_some_and(|s| s.kind == "battery")
                || matches!(
                    self.id.as_str(),
                    "left"
                        | "right"
                        | "case"
                        | "earbud"
                        | "watch"
                        | "speaker"
                        | "level0"
                        | "level1"
                        | "level2"
                ))
        {
            return None;
        }
        let percent = self
            .value
            .strip_suffix('%')?
            .parse::<u8>()
            .ok()
            .filter(|n| *n <= 100)?;
        Some(BatteryPart {
            id: self.id.clone(),
            label: self.label.clone(),
            percent,
            charging: self.style.as_ref().and_then(|s| s.charging),
        })
    }
}
impl BluetoothDevice {
    pub fn display_name(&self) -> Option<&str> {
        [self.alias.trim(), self.name.trim()].into_iter().find(|s| {
            !s.is_empty()
                && !s
                    .replace(['-', '_'], ":")
                    .eq_ignore_ascii_case(&self.address)
        })
    }
    pub fn batteries(&self) -> Vec<BatteryPart> {
        let mut parts: Vec<_> = self
            .controls
            .iter()
            .filter_map(BluetoothControl::battery_part)
            .collect();
        if parts.is_empty()
            && let Some(percent) = self.battery.filter(|p| *p <= 100)
        {
            parts.push(BatteryPart {
                id: "device".into(),
                label: "Battery".into(),
                percent,
                charging: None,
            });
        }
        parts
    }
    pub fn matches_audio(&self, name: &str) -> bool {
        self.connected
            && self.address.len() == 17
            && name.starts_with("bluez")
            && name
                .replace('_', ":")
                .to_ascii_lowercase()
                .contains(&self.address.to_ascii_lowercase())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_endpoint_and_preset_matching() {
        let mut d = BluetoothDevice {
            connected: true,
            address: "AB:12:34:56:78:90".into(),
            ..Default::default()
        };
        assert!(d.matches_audio("bluez_output.ab_12_34_56_78_90.1"));
        assert!(!d.matches_audio("alsa_output.ab_12_34_56_78_90.1"));
        d.connected = false;
        assert!(!d.matches_audio("bluez_input.ab_12_34_56_78_90"));
        let mut c = BluetoothControl {
            id: "noise".into(),
            choices: vec!["ANC".into(), "Off".into()],
            value: "Off".into(),
            ..Default::default()
        };
        assert!(c.preset_value("ANC"));
        assert!(!c.preset_value("Ambient"));
        c.id = "find".into();
        assert!(!c.preset_value("ANC"));
    }
    #[test]
    fn fallback_and_components() {
        let mut d = BluetoothDevice {
            address: "AB:12:34:56:78:90".into(),
            alias: "ab-12-34-56-78-90".into(),
            name: " ".into(),
            battery: Some(78),
            ..Default::default()
        };
        assert!(d.display_name().is_none());
        d.alias = "My buds".into();
        assert_eq!(d.display_name(), Some("My buds"));
        assert_eq!(d.batteries()[0].percent, 78);
        for (id, value) in [("left", "0%"), ("right", "64%"), ("case", "255%")] {
            d.controls.push(BluetoothControl {
                id: id.into(),
                value: value.into(),
                ..Default::default()
            });
        }
        assert_eq!(
            d.batteries().iter().map(|b| b.percent).collect::<Vec<_>>(),
            [0, 64]
        );
    }
}
