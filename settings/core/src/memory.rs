//! Capacity is stable across a session. Pressure is sampled at decision points.
use std::sync::OnceLock;

fn kib(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut fields = line.strip_prefix(name)?.split_whitespace();
        let value = fields.next()?.parse().ok()?;
        (fields.next()? == "kB").then_some(value)
    })
}

pub fn constrained() -> bool {
    static LOW: OnceLock<bool> = OnceLock::new();
    *LOW.get_or_init(|| {
        std::env::var("UFLINUX_PREVIEW_LOW_MEMORY").as_deref() == Ok("1")
            || std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|text| kib(&text, "MemTotal:"))
                .is_some_and(|kb| kb <= 2 * 1024 * 1024)
    })
}

pub fn pressure() -> bool {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| kib(&text, "MemAvailable:"))
        .is_some_and(|kb| kb < 160 * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_available_from_free_and_unknown() {
        let info = "MemFree:   51 kB\nMemAvailable:  163840 kB\n";
        assert_eq!(kib(info, "MemAvailable:"), Some(163840));
        assert_eq!(kib("MemAvailable: 42 MB", "MemAvailable:"), None);
        assert_eq!(kib(info, "MemTotal:"), None);
    }
}
