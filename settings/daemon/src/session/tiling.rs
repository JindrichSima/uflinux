//! Pila watches this managed include, including its creation and atomic replacement.
use settings_core::{Result, WindowTiling, files};
use std::path::PathBuf;

fn path() -> PathBuf {
    files::config_dir().with_file_name("pila/uflinux-tiling.toml")
}

fn parse(text: &str) -> Result<WindowTiling> {
    let value: WindowTiling = toml::from_str(text).map_err(|e| e.to_string())?;
    value.validate()?;
    Ok(value)
}

pub(super) fn load() -> WindowTiling {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| parse(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save(value: &WindowTiling) -> Result<()> {
    value.validate()?;
    let text = toml::to_string(value).map_err(|e| e.to_string())?;
    files::atomic(&path(), text.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_fragment_round_trip() {
        let mut settings = WindowTiling::default();
        settings.tiling.layouts.swap(1, 3);
        settings.tiling.layouts[0].visible = false;
        settings.gaps = 7;
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(parse(&text).unwrap(), settings);
        assert!(parse(&text.replace("gaps = 7", "gaps = 129")).is_err());
        assert!(parse(&format!("autostart = []\n{text}")).is_err());
    }
}
