use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub const NETWORK_NOTE: &str = install_msg(
    "UFlinux installs from this media. Software suites and NVIDIA drivers require internet access.",
);
pub const OFFLINE: &str =
    mark("No internet connection. Connect to download optional software or continue offline.");
pub const CHECK: &str = mark("Check again");
pub const CHECKING: &str = mark("Checking internet connection…");
pub const RETRY: &str = mark("Retry");
pub const SKIP: &str = mark("Skip");
pub const SKIPPED: &str = mark("Skipped software");
pub const FAILED: &str = mark("Could not install optional software");

pub struct Suite {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub icons: &'static [&'static str],
}
pub const SUITES: &[Suite] = &[
    Suite {
        id: "office",
        name: mark("Office"),
        description: mark("LibreOffice Writer, Calc, Impress, Draw, Base and Math"),
        icons: &[
            "libreoffice-writer",
            "libreoffice-calc",
            "libreoffice-impress",
        ],
    },
    Suite {
        id: "graphics",
        name: mark("Graphics"),
        description: mark("Edit photos and illustrations with GIMP and Inkscape"),
        icons: &["gimp", "inkscape"],
    },
    Suite {
        id: "development",
        name: mark("Development"),
        description: mark("GNOME Builder, Git, GCC, G++, Make and build tools"),
        icons: &["gnome-builder", "git", "utilities-terminal"],
    },
    Suite {
        id: "htpc",
        name: mark("HTPC"),
        description: mark("Play movies and music with Kodi"),
        icons: &["kodi"],
    },
    Suite {
        id: "gaming",
        name: mark("Gaming"),
        description: mark("Play and chat with Steam and Discord"),
        icons: &["steam", "discord"],
    },
    Suite {
        id: "virtualization",
        name: mark("Virtualization"),
        description: mark("Virtual Machine Manager, QEMU, KVM and libvirt"),
        icons: &["virt-manager", "qemu"],
    },
];

pub fn suites(arch: &str) -> impl Iterator<Item = &'static Suite> {
    SUITES
        .iter()
        .filter(move |s| s.id != "gaming" || arch == "x86_64")
}

pub fn validate_suites(ids: &BTreeSet<String>, arch: &str) -> Result<(), String> {
    if ids.iter().any(|id| !suites(arch).any(|s| s.id == id)) {
        return Err(mark("Unsupported software suite").into());
    }
    Ok(())
}

#[derive(Default, Deserialize, Clone, PartialEq, Eq)]
pub struct Software {
    pub connected: bool,
    pub nvidia: bool,
}

// The Python installer owns the package names and the hardware policy. A failed
// probe must never prevent an offline installation.
fn software_helper() -> Command {
    Command::new(if setup_process() {
        "/usr/libexec/uflinux-oobe-apply"
    } else {
        "/usr/sbin/uflinux-install"
    })
}

pub fn stage_title(stage: usize) -> &'static str {
    if setup_process() && stage == 5 {
        setup_msg("Finishing setup")
    } else {
        STAGES[stage]
    }
}

pub fn software_status() -> Software {
    software_helper()
        .arg("--software-status")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or_default()
}

pub type Sizes = BTreeMap<String, [u64; 2]>;
pub fn suite_sizes() -> Sizes {
    software_helper()
        .arg("--suite-sizes")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or_default()
}

impl Wizard {
    pub fn update_software(&mut self, status: Software) {
        if self.software.nvidia != status.nvidia
            || (self.software.connected != status.connected
                && (status.nvidia || !self.suites.is_empty()))
        {
            self.acknowledgement = false;
        }
        self.software = status;
    }

    pub fn software_summary(&self) -> String {
        let tr = |s| translate(s, self.language);
        let mut summary = format!("{} · {}", tr(mark("Selected suites")), self.suites.len());
        let bytes = self
            .suites
            .iter()
            .filter_map(|s| self.sizes.get(s))
            .map(|s| s[0])
            .sum::<u64>();
        if bytes > 0 {
            summary.push_str(&format!(
                "   ·   {} ≈ {} MiB",
                tr(mark("Download")),
                bytes.div_ceil(1 << 20)
            ));
        }
        if self.suites.iter().any(|s| !self.sizes.contains_key(s)) {
            summary.push_str(&format!("   ·   {}", tr(mark("Some sizes unavailable"))));
        }
        summary
    }
}

pub const STAGES: [&str; 6] = [
    install_msg("Preparing storage"),
    install_msg("Installing base system"),
    install_msg("Installing NVIDIA drivers"),
    mark("Installing software suites"),
    mark("Configuring the system"),
    install_msg("Finishing installation"),
];
pub fn software_name(id: &str, language: Language) -> String {
    SUITES
        .iter()
        .find(|s| s.id == id)
        .map_or_else(|| id.to_owned(), |s| translate(s.name, language))
}
