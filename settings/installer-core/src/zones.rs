pub use settings_core::zones::*;
use std::sync::OnceLock;

pub fn land() -> &'static [Vec<(f64, f64)>] {
    static LAND: OnceLock<Vec<Vec<(f64, f64)>>> = OnceLock::new();
    LAND.get_or_init(|| {
        include_str!("../data/land.txt")
            .lines()
            .map(|line| {
                line.split_whitespace()
                    .filter_map(|pair| {
                        let (lon, lat) = pair.split_once(',')?;
                        Some((lon.parse().ok()?, lat.parse().ok()?))
                    })
                    .collect()
            })
            .collect()
    })
}

pub fn local_time(id: &str) -> String {
    // No process-global timezone changes. Call from a worker or capture only on selection.
    std::process::Command::new("date")
        .env("TZ", id)
        .arg("+%H:%M %Z")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}
