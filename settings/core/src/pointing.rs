//! Device-class defaults and individual mouse overrides.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Mouse,
    Touchpad,
    Trackpoint,
    Trackball,
    GraphicsTablet,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Mouse,
        Self::Touchpad,
        Self::Trackpoint,
        Self::Trackball,
        Self::GraphicsTablet,
    ];
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    Flat,
    Adaptive,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Control {
    AccelProfile,
    AccelSpeed,
    ScrollFactor,
    NaturalScroll,
    LeftHanded,
    MiddleEmulation,
    Tap,
    DisableWhileTyping,
}

impl Control {
    pub fn applies_to(self, kind: Kind) -> bool {
        match kind {
            Kind::Mouse | Kind::Trackball => !matches!(self, Self::Tap | Self::DisableWhileTyping),
            Kind::Touchpad => !matches!(self, Self::LeftHanded | Self::MiddleEmulation),
            Kind::Trackpoint => matches!(
                self,
                Self::AccelProfile | Self::AccelSpeed | Self::ScrollFactor | Self::NaturalScroll
            ),
            Kind::GraphicsTablet => false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Device {
    pub kind: Kind,
    pub name: String,
    pub controls: Vec<Control>,
    #[serde(default)]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MouseTarget {
    pub connection_id: String,
    pub profile_id: String,
}

impl Device {
    pub fn mouse_target(&self) -> Option<MouseTarget> {
        if self.kind != Kind::Mouse {
            return None;
        }
        Some(MouseTarget {
            connection_id: self.connection_id.clone()?,
            profile_id: self.profile_id.clone()?,
        })
    }
}

/// The session encodes the hardware identity as lowercase hexadecimal bytes.
pub fn valid_mouse_profile_id(id: &str) -> bool {
    (2..=512).contains(&id.len())
        && id.len().is_multiple_of(2)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct ProfileSettings {
    pub accel_profile: Option<Profile>,
    pub accel_speed: Option<f64>,
    pub scroll_factor: Option<f64>,
    pub natural_scroll: Option<bool>,
    pub left_handed: Option<bool>,
    pub middle_emulation: Option<bool>,
    pub tap: Option<bool>,
    pub disable_while_typing: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "control", content = "value", rename_all = "kebab-case")]
pub enum Setting {
    AccelProfile(Option<Profile>),
    AccelSpeed(Option<f64>),
    ScrollFactor(Option<f64>),
    NaturalScroll(Option<bool>),
    LeftHanded(Option<bool>),
    MiddleEmulation(Option<bool>),
    Tap(Option<bool>),
    DisableWhileTyping(Option<bool>),
}

impl ProfileSettings {
    pub fn set(&mut self, kind: Kind, setting: Setting) -> crate::Result<()> {
        if !setting.control().applies_to(kind) {
            return Err(crate::mark("This setting is unavailable for this device type").into());
        }
        match setting {
            Setting::AccelProfile(v) => self.accel_profile = v,
            Setting::AccelSpeed(v) => self.accel_speed = v,
            Setting::ScrollFactor(v) => self.scroll_factor = v,
            Setting::NaturalScroll(v) => self.natural_scroll = v,
            Setting::LeftHanded(v) => self.left_handed = v,
            Setting::MiddleEmulation(v) => self.middle_emulation = v,
            Setting::Tap(v) => self.tap = v,
            Setting::DisableWhileTyping(v) => self.disable_while_typing = v,
        }
        self.validate(kind)
    }

    pub fn with_fallback(&self, base: &Self) -> Self {
        Self {
            accel_profile: self.accel_profile.or(base.accel_profile),
            accel_speed: self.accel_speed.or(base.accel_speed),
            scroll_factor: self.scroll_factor.or(base.scroll_factor),
            natural_scroll: self.natural_scroll.or(base.natural_scroll),
            left_handed: self.left_handed.or(base.left_handed),
            middle_emulation: self.middle_emulation.or(base.middle_emulation),
            tap: self.tap.or(base.tap),
            disable_while_typing: self.disable_while_typing.or(base.disable_while_typing),
        }
    }

    pub fn validate(&self, kind: Kind) -> crate::Result<()> {
        use Control::*;
        let settings = [
            (AccelProfile, self.accel_profile.is_some()),
            (AccelSpeed, self.accel_speed.is_some()),
            (ScrollFactor, self.scroll_factor.is_some()),
            (NaturalScroll, self.natural_scroll.is_some()),
            (LeftHanded, self.left_handed.is_some()),
            (MiddleEmulation, self.middle_emulation.is_some()),
            (Tap, self.tap.is_some()),
            (DisableWhileTyping, self.disable_while_typing.is_some()),
        ];
        if kind == Kind::GraphicsTablet
            || settings
                .into_iter()
                .any(|(c, set)| set && !c.applies_to(kind))
        {
            return Err(crate::mark("This setting is unavailable for this device type").into());
        }
        if self
            .accel_speed
            .is_some_and(|speed| !(-1.0..=1.0).contains(&speed))
        {
            return Err(crate::mark("Pointer speed is out of range").into());
        }
        if self
            .scroll_factor
            .is_some_and(|speed| !(0.1..=10.0).contains(&speed))
        {
            return Err(crate::mark("Scroll speed is out of range").into());
        }
        Ok(())
    }
}

impl Setting {
    pub fn control(self) -> Control {
        match self {
            Self::AccelProfile(_) => Control::AccelProfile,
            Self::AccelSpeed(_) => Control::AccelSpeed,
            Self::ScrollFactor(_) => Control::ScrollFactor,
            Self::NaturalScroll(_) => Control::NaturalScroll,
            Self::LeftHanded(_) => Control::LeftHanded,
            Self::MiddleEmulation(_) => Control::MiddleEmulation,
            Self::Tap(_) => Control::Tap,
            Self::DisableWhileTyping(_) => Control::DisableWhileTyping,
        }
    }
}

pub type Profiles = BTreeMap<Kind, ProfileSettings>;
pub type MouseProfiles = BTreeMap<String, ProfileSettings>;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct State {
    /// None means the compositor cannot inspect input in this session.
    pub devices: Option<Vec<Device>>,
    pub profiles: Profiles,
    #[serde(default)]
    pub mice: MouseProfiles,
}

impl State {
    pub fn mouse(&self, target: &MouseTarget) -> Option<&Device> {
        self.devices.iter().flatten().find(|device| {
            device.kind == Kind::Mouse
                && device.connection_id.as_ref() == Some(&target.connection_id)
                && device.profile_id.as_ref() == Some(&target.profile_id)
        })
    }

    pub fn profile(&self, kind: Kind, mouse: Option<&MouseTarget>) -> ProfileSettings {
        let baseline = self.profiles.get(&kind).cloned().unwrap_or_default();
        mouse
            .and_then(|mouse| self.mice.get(&mouse.profile_id))
            .map_or_else(
                || baseline.clone(),
                |profile| profile.with_fallback(&baseline),
            )
    }
}
