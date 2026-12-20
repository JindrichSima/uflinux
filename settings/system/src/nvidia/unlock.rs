use super::{BEGIN, END};
use settings_core::{NvidiaUnlockStatus, Result};
use std::{collections::BTreeMap, fs};

const TARGETS: &str = "gpu_unlock.targets=";
const MODULES: &str = "modules=";
const MODULE: &str = "gpu_unlock";

pub(super) fn default_targets() -> String {
    // Older installed driver APKs still work during an independent Settings upgrade.
    fs::read_to_string("/usr/share/uflinux/nvidia/gpu-unlock.targets")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| value == "all")
        .unwrap_or_else(|| "all".into())
}

fn unquote(word: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(value) = word
            .strip_prefix(quote)
            .and_then(|value| value.strip_suffix(quote))
        {
            return value;
        }
    }
    word
}

pub(super) fn targets(line: &str) -> Option<&str> {
    line.split_whitespace()
        .rev()
        .find_map(|word| unquote(word).strip_prefix(TARGETS).map(unquote))
}

fn pci_address(value: &str) -> bool {
    let mut parts = value.split([':', '.']);
    let is_hex = |part: &str| part.bytes().all(|byte| byte.is_ascii_hexdigit());
    parts
        .next()
        .is_some_and(|part| (4..=8).contains(&part.len()) && is_hex(part))
        && parts
            .next()
            .is_some_and(|part| part.len() == 2 && is_hex(part))
        && parts
            .next()
            .is_some_and(|part| part.len() == 2 && is_hex(part))
        && parts
            .next()
            .is_some_and(|part| part.len() == 1 && is_hex(part))
        && parts.next().is_none()
}

fn entry_lines(text: &str) -> [Option<usize>; 3] {
    let mut inside = false;
    let mut mode = None;
    let mut entries = [None; 3];
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line == BEGIN {
            inside = true;
        } else if line == END {
            inside = false;
            mode = None;
        } else if inside && line.starts_with("menuentry ") {
            mode = line.split_whitespace().find_map(|word| match word {
                "uflinux-nvidia-standard" => Some(0),
                "uflinux-nvidia-debug" => Some(1),
                "uflinux-nvidia-tty" => Some(2),
                _ => None,
            });
        } else if inside && super::command_line(line, super::Kind::Grub) {
            if let Some(mode) = mode.take() {
                entries[mode] = Some(index);
            }
        }
    }
    entries
}

pub(super) fn configured(text: &str) -> Option<&str> {
    let standard = text.lines().nth(entry_lines(text)[0]?)?;
    Some(targets(standard).unwrap_or_default())
}

pub(super) fn existing_targets(text: &str) -> Option<&str> {
    entry_lines(text)
        .into_iter()
        .flatten()
        .find_map(|index| text.lines().nth(index).and_then(targets))
}

pub(super) fn update(text: &str, requested: Option<&str>) -> Result<String> {
    let entries = entry_lines(text);
    let Some(standard) = entries[0] else {
        return Err(crate::mark("The NVIDIA Standard boot entry could not be found").into());
    };
    let mut lines: Vec<_> = text.split('\n').map(str::to_owned).collect();
    let default = default_targets();
    let chosen = requested
        .or_else(|| existing_targets(text))
        .unwrap_or(&default);
    if !chosen.is_empty() && chosen != "all" && !chosen.split(',').all(pci_address) {
        return Err(
            crate::mark("The NVIDIA boot entries contain an invalid GPU unlock target").into(),
        );
    }
    let chosen = chosen.to_owned();
    for index in entries.into_iter().flatten() {
        lines[index] = kernel_line(&lines[index], (index == standard).then_some(&chosen));
    }
    Ok(lines.join("\n"))
}

fn kernel_line(line: &str, target: Option<&str>) -> String {
    let mut result = String::new();
    let mut modules = Vec::new();
    let mut changed_modules = false;
    // Keep the original argument text and spacing outside the two options we own.
    for segment in line.split_inclusive(char::is_whitespace) {
        let word = unquote(segment.trim_end());
        if word.starts_with(TARGETS) {
            continue;
        }
        if let Some(list) = word.strip_prefix(MODULES).map(unquote) {
            modules = list
                .split(',')
                .filter(|module| !module.is_empty() && *module != MODULE)
                .collect();
            changed_modules = true;
        } else {
            result.push_str(segment);
        }
    }
    if target.is_some_and(|value| !value.is_empty()) {
        modules.push(MODULE);
        changed_modules = true;
    }
    let mut result = result.trim_end().to_owned();
    if changed_modules && !modules.is_empty() {
        result.push_str(&format!(" {MODULES}{}", modules.join(",")));
    }
    if let Some(value) = target {
        result.push_str(&format!(" {TARGETS}{value}"));
    }
    result
}

pub(super) fn card_statuses(
    requested: &str,
    active: Option<&str>,
    addresses: impl IntoIterator<Item = String>,
    log: Option<&str>,
) -> BTreeMap<String, NvidiaUnlockStatus> {
    use NvidiaUnlockStatus::{Disabled, Error, Working};

    let mut outcomes = BTreeMap::new();
    for line in log.into_iter().flat_map(str::lines) {
        let Some((prefix, message)) = line.split_once(": gpu_unlock: ") else {
            continue;
        };
        let Some(address) = prefix
            .split_whitespace()
            .last()
            .filter(|value| pci_address(value))
        else {
            continue;
        };
        let outcome = match message.trim() {
            "unlocked" | "still unlocked after resume" | "unlocked again after resume" => Working,
            reason if reason.contains(" failed") || reason.starts_with("not bound to nvidia") => {
                Error {
                    reason: reason.into(),
                }
            }
            _ => continue,
        };
        outcomes.insert(address.to_ascii_lowercase(), outcome);
    }

    let targeted = |target: &str, address: &str| {
        target == "all"
            || target
                .split(',')
                .any(|value| value.eq_ignore_ascii_case(address))
    };
    addresses
        .into_iter()
        .map(|address| {
            let status = if !targeted(requested, &address)
                && !active.is_some_and(|targets| targeted(targets, &address))
            {
                Disabled
            } else if let Some(outcome) = outcomes.remove(&address) {
                match (active, outcome) {
                    (Some(targets), Working) if targeted(targets, &address) => Working,
                    (_, Working) => Error {
                        reason: crate::mark("The GPU unlock module is inactive").into(),
                    },
                    (_, error) => error,
                }
            } else {
                let reason = match (active, log) {
                    (None, _) => crate::mark("The GPU unlock module did not load"),
                    (_, None) => crate::mark("The kernel log could not be read"),
                    _ => crate::mark("The kernel did not report an unlock for this GPU"),
                };
                Error {
                    reason: reason.into(),
                }
            };
            (address, status)
        })
        .collect()
}

pub(super) fn kernel_log() -> Option<String> {
    // Read the ring without consuming it. klogctl avoids a subprocess with an
    // undrained pipe when the boot log is larger than the pipe buffer.
    const SIZE_BUFFER: libc::c_int = 10;
    const READ_ALL: libc::c_int = 3;
    let size = unsafe { libc::klogctl(SIZE_BUFFER, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return None;
    }
    let mut buffer = vec![0; size as usize];
    let length = unsafe { libc::klogctl(READ_ALL, buffer.as_mut_ptr().cast(), size) };
    if length < 0 {
        return None;
    }
    buffer.truncate(length as usize);
    Some(String::from_utf8_lossy(&buffer).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use NvidiaUnlockStatus::{Disabled, Error, Working};

    const FIRST: &str = "0000:01:00.0";
    const SECOND: &str = "0000:08:00.0";
    const LOG: &str = "\
<6>[    4.039] pci 0000:01:00.0: gpu_unlock: unlocked
<3>[    4.059] pci 0000:08:00.0: gpu_unlock: firmware load failed (-2)
<6>[    7.000] kernel command line: gpu_unlock.targets=all
";

    fn status(
        targets: &str,
        active: Option<&str>,
        log: Option<&str>,
    ) -> BTreeMap<String, NvidiaUnlockStatus> {
        card_statuses(targets, active, [FIRST.into(), SECOND.into()], log)
    }

    #[test]
    fn boot_results_are_named_by_address_and_resume_uses_the_latest_result() {
        let boot = status("all", Some("all"), Some(LOG));
        assert_eq!(boot[FIRST], Working);
        assert!(matches!(&boot[SECOND], Error { reason } if reason == "firmware load failed (-2)"));

        let log = format!(
            "{LOG}<3>[ 421.8] nvidia {FIRST}: gpu_unlock: unlock after resume failed (-5)\n"
        );
        let resumed = status("all", Some("all"), Some(&log));
        assert!(
            matches!(&resumed[FIRST], Error { reason } if reason == "unlock after resume failed (-5)")
        );
    }

    #[test]
    fn omitted_targets_and_bypass_are_disabled() {
        let bypass = status("", None, None);
        assert_eq!(bypass[FIRST], Disabled);
        assert_eq!(bypass[SECOND], Disabled);
        let targeted = status(FIRST, Some(FIRST), Some(LOG));
        assert_eq!(targeted[FIRST], Working);
        assert_eq!(targeted[SECOND], Disabled);
    }

    #[test]
    fn a_request_is_not_proof_the_module_or_unlock_worked() {
        let missing_module = status("all", None, None);
        assert!(
            matches!(&missing_module[FIRST], Error { reason } if reason.contains("did not load"))
        );
        let unreadable = status("all", Some("all"), None);
        assert!(
            matches!(&unreadable[FIRST], Error { reason } if reason.contains("could not be read"))
        );
        let no_result = status(
            "all",
            Some("all"),
            Some("gpu_unlock: loading out-of-tree module"),
        );
        assert!(matches!(&no_result[FIRST], Error { reason } if reason.contains("did not report")));
    }
}
