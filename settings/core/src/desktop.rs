//! Preferences shared by the shell, Settings and the Pila session layer.
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub search: u32,
    pub start_menu_search: bool,
    pub files: bool,
    pub hidden: bool,
    pub content: bool,
    pub overview: bool,
    pub show_desktop: bool,
    pub all_desktops: bool,
    pub dynamic: bool,
    pub hot_corner: bool,
    pub corner: u32,
    pub delay: u32,
    pub reduced_motion: u32,
    pub open: bool,
    pub close: bool,
    pub minimize: bool,
    pub slide: bool,
    pub spread: bool,
    pub popups: bool,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            search: 0,
            start_menu_search: false,
            files: true,
            hidden: false,
            content: false,
            overview: true,
            show_desktop: true,
            all_desktops: false,
            dynamic: false,
            hot_corner: false,
            corner: 0,
            delay: 200,
            reduced_motion: 1,
            open: true,
            close: true,
            minimize: true,
            slide: true,
            spread: true,
            popups: true,
        }
    }
}
impl Desktop {
    pub fn motion(&self) -> bool {
        if self.reduced_motion == 0
            && std::env::var("UFLINUX_SOFTWARE_RENDERING").as_deref() == Ok("true")
        {
            return false;
        }
        self.motion_for(&std::env::var("UFLINUX_RENDERER").unwrap_or_default())
    }
    fn motion_for(&self, renderer: &str) -> bool {
        let name = renderer.trim().to_ascii_lowercase();
        match self.reduced_motion {
            1 => false,
            2 => true,
            _ => {
                !name.is_empty()
                    && ![
                        "llvmpipe",
                        "softpipe",
                        "swrast",
                        "lavapipe",
                        "swiftshader",
                        "software",
                        "unknown",
                        "cpu",
                    ]
                    .iter()
                    .any(|v| name.contains(v))
            }
        }
    }
    pub fn layer(&self) -> crate::Result<String> {
        if self.search > 2 || self.reduced_motion > 2 || self.corner > 3 || self.delay > 1000 {
            return Err(crate::mark("Invalid desktop preferences").into());
        }
        let position =
            ["top-left", "top-right", "bottom-left", "bottom-right"][self.corner as usize];
        let duration = |on: bool, ms: u32| if on { ms.to_string() } else { "false".into() };
        Ok(format!(
            r#"dynamic-workspaces = {}
automatic-motion = {}
workspaces = 1
[overview]
hot-corner = {}
hot-corner-position = "{}"
hot-corner-delay = {}
[animations]
enabled = {}
window-open = {}
window-close = {}
minimize = {}
maximize = false
hot-corner = false
workspace = {}
overview = {}
layer = {}
"#,
            self.dynamic,
            self.reduced_motion == 0,
            self.hot_corner,
            position,
            self.delay,
            self.motion(),
            duration(self.open, 120),
            duration(self.close, 90),
            duration(self.minimize, 120),
            duration(self.slide, 150),
            duration(self.spread, 150),
            duration(self.popups, 100)
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_menu_search_is_opt_in() {
        let legacy: Desktop = serde_json::from_str(r#"{"search":1}"#).unwrap();
        assert!(!Desktop::default().start_menu_search);
        assert!(!legacy.start_menu_search);
        assert_eq!(legacy.search, 1);
        let enabled = Desktop {
            start_menu_search: true,
            ..legacy
        };
        let saved = serde_json::to_string(&enabled).unwrap();
        assert_eq!(serde_json::from_str::<Desktop>(&saved).unwrap(), enabled);
    }

    #[test]
    fn dynamic_desktops_are_opt_in() {
        let defaults: Desktop = serde_json::from_str("{}").unwrap();
        assert!(!defaults.dynamic);
        assert!(
            defaults
                .layer()
                .unwrap()
                .contains("dynamic-workspaces = false")
        );
        let saved: Desktop = serde_json::from_str(r#"{"dynamic":true}"#).unwrap();
        assert!(saved.layer().unwrap().contains("dynamic-workspaces = true"));
    }

    #[test]
    fn motion_policy() {
        let mut d: Desktop = serde_json::from_str("{}").unwrap();
        assert_eq!(d.reduced_motion, 1);
        assert!(!d.motion_for("AMD Radeon"));
        let default_layer = d.layer().unwrap();
        assert!(default_layer.contains("automatic-motion = false"));
        assert!(default_layer.contains("enabled = false"));
        d = serde_json::from_str(r#"{"reduced_motion":0}"#).unwrap();
        for r in [
            "",
            "unknown",
            "llvmpipe (LLVM)",
            "Zink (lavapipe)",
            "SwiftShader",
        ] {
            assert!(!d.motion_for(r))
        }
        for r in ["Mesa Intel UHD", "zink Vulkan NVIDIA", "AMD Radeon"] {
            assert!(d.motion_for(r))
        }
        d.reduced_motion = 1;
        assert!(!d.motion_for("AMD Radeon"));
        d.reduced_motion = 2;
        assert!(d.motion_for("software"));
        d.corner = 4;
        assert!(d.layer().is_err());
    }
}
