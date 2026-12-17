//! Modes share page IDs so the live installer's shortcuts stay stable.
use super::*;
use std::fs::File;

pub const NETWORK_TRANSFER: &str =
    install_msg("Saved network settings and credentials will be copied to this computer.");
pub const NETWORK_TRANSFER_FAILED: &str = install_msg(
    "Could not transfer saved network settings. Set up your connection in Settings.",
);
pub const OEM: &str = install_msg("OEM installation");
pub const OEM_NOTE: &str = install_msg(
    "Install UFlinux now. The owner will set up their account, language and apps on first boot.",
);
pub const PENDING: &str = "/var/lib/uflinux/oobe/pending";
pub const START: &str = setup_msg("Get Started");
pub const SHUTDOWN: &str = mark("Shut Down");
pub const APPLY: &str = setup_msg("Finish setup");
pub const BUSY: &str =
    setup_msg("Setup is active on another console. Finish there or go back to Welcome.");
pub const CONTINUE: &str = setup_msg("Continue");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Standard,
    Oem,
    FirstBoot,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Submission {
    Install(Request),
    Setup(SetupRequest),
}

// No block devices, target paths, bootloader or driver options on this interface.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub version: u8,
    pub account: Account,
    pub locale: String,
    pub region: String,
    pub keyboard: String,
    pub keyboard_variant: String,
    pub timezone: String,
    pub suites: BTreeSet<String>,
    pub console: Option<String>,
}

impl SetupRequest {
    pub fn validate(&self, arch: &str) -> Result<(), String> {
        if self.version != VERSION
            || !uflinux_locale::valid(&self.locale)
            || !(self.region == "auto" || uflinux_locale::valid(&self.region))
            || !uflinux_locale::valid_keyboard(&self.keyboard, &self.keyboard_variant)
            || !zones::valid(&self.timezone)
            || self
                .console
                .as_ref()
                .is_some_and(|id| id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(mark("Invalid installer request").into());
        }
        validate_account(&self.account)?;
        validate_suites(&self.suites, arch)
    }
}

pub fn pending() -> bool {
    std::path::Path::new(PENDING).is_file() && !std::path::Path::new("/run/uflinux-live").exists()
}

// Claim on Continue, not on launch. Idle serial consoles and the greeter
// can both show Welcome. A crash automatically releases the file lock.
pub fn claim() -> Result<File, String> {
    let file = File::open(PENDING).map_err(|e| e.to_string())?;
    file.try_lock().map_err(|_| BUSY.to_owned())?;
    if !pending() {
        return Err(setup_msg("Setup is not pending").into());
    }
    Ok(file)
}

impl Wizard {
    pub fn first_boot() -> Self {
        let mut wizard = Self {
            mode: Mode::FirstBoot,
            ..Self::default()
        };
        wizard.discovery.arch = Command::new("apk")
            .arg("--print-arch")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_else(|| std::env::consts::ARCH.into());
        wizard.account.hostname = std::fs::read_to_string("/etc/hostname")
            .unwrap_or_else(|_| "uflinux".into())
            .trim()
            .into();
        wizard
    }

    pub fn steps(&self) -> &'static [usize] {
        match self.mode {
            Mode::Oem => &[0, 3, 6, 7],
            _ => &[0, 1, 2, 3, 4, 5, 6, 7],
        }
    }

    pub fn title(&self, step: usize) -> &'static str {
        match (self.mode, step) {
            (Mode::FirstBoot, 3) => setup_msg("Connect to a network"),
            (Mode::FirstBoot, 7) => setup_msg("Getting ready"),
            _ => STEPS[step],
        }
    }

    pub fn previous(&mut self) {
        if let Some(&step) = self.steps().iter().rev().find(|&&i| i < self.step) {
            self.step = step;
        }
    }

    pub fn choose_install(&mut self, mode: Mode) {
        if self.mode != mode {
            let language = self.language;
            let preferences = self.preferences();
            let keyboard_chosen = self.keyboard_chosen;
            let discovery = std::mem::take(&mut self.discovery);
            let software = std::mem::take(&mut self.software);
            *self = Self {
                mode,
                discovery,
                software,
                ..Self::default()
            };
            self.select(Kind::Display, language.locale);
            self.region = preferences.region;
            self.keyboard = preferences.keyboard;
            self.keyboard_variant = preferences.variant;
            self.keyboard_chosen = keyboard_chosen;
        }
    }

    pub fn submission(&self) -> Result<Submission, String> {
        if self.mode != Mode::FirstBoot {
            return self.request().map(Submission::Install);
        }
        for &step in self.steps() {
            self.validate(step)?;
        }
        let setup = SetupRequest {
            version: VERSION,
            account: self.account.clone(),
            locale: self.language.locale.into(),
            region: self.region.clone(),
            keyboard: self.keyboard.clone(),
            keyboard_variant: self.keyboard_variant.clone(),
            timezone: self.timezone.clone(),
            suites: self.suites.clone(),
            console: std::env::var("UFLINUX_SETUP_CONSOLE").ok(),
        };
        setup.validate(&self.discovery.arch)?;
        Ok(Submission::Setup(setup))
    }
}

pub use settings_core::{Action as NetAction, Network};
pub type NetworkSender = async_channel::Sender<NetAction>;

// The text wizard owns its own GLib loop. GTK already runs the default context.
// Agent replies must be dispatched while ConnMan's Connect call is pending.
pub fn network_client(
    terminal: bool,
    update: impl Fn(Result<Network, String>) + Send + 'static,
) -> NetworkSender {
    let (tx, rx) = async_channel::unbounded();
    let start = move || {
        let update = std::rc::Rc::new(update);
        glib::spawn_future_local(async move {
            let notify = update.clone();
            let client = async {
                let bus = gio::bus_get_future(gio::BusType::System)
                    .await
                    .map_err(|e| e.to_string())?;
                settings_core::connman::Client::new(&bus, std::rc::Rc::new(move |n| notify(Ok(n))))
                    .await
            }
            .await;
            let client = match client {
                Ok(c) => c,
                Err(_) => {
                    update(Err(mark("Network unavailable").into()));
                    return;
                }
            };
            while let Ok(action) = rx.recv().await {
                let client = client.clone();
                let update = update.clone();
                glib::spawn_future_local(async move {
                    if client.execute(&action).await.is_err() {
                        update(Err(mark("Connection failed. Try again.").into()));
                    }
                });
            }
        });
    };
    if terminal {
        std::thread::spawn(move || {
            let main = glib::MainLoop::new(None, false);
            start();
            main.run();
        });
    } else {
        start();
    }
    tx
}

pub fn suggested_user(name: &str) -> String {
    name.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .skip_while(|c| !c.is_ascii_lowercase())
        .take(31)
        .collect()
}

// Use the current greeter socket exactly once. No on-disk autologin setting.
pub fn open_desktop(user: &str, password: &str) -> std::io::Result<()> {
    use serde_json::json;
    use std::{
        io::{Error, Read},
        os::unix::net::UnixStream,
    };
    let mut socket = UnixStream::connect(
        std::env::var_os("GREETD_SOCK").ok_or_else(|| Error::other("greetd"))?,
    )?;
    socket.set_read_timeout(Some(std::time::Duration::from_secs(15)))?;
    let mut exchange = |value: serde_json::Value| -> std::io::Result<serde_json::Value> {
        let data = serde_json::to_vec(&value)?;
        socket.write_all(&(data.len() as u32).to_ne_bytes())?;
        socket.write_all(&data)?;
        let mut size = [0; 4];
        socket.read_exact(&mut size)?;
        let length = u32::from_ne_bytes(size) as usize;
        if length > 65536 {
            return Err(Error::other("greetd"));
        }
        let mut bytes = vec![0; length];
        socket.read_exact(&mut bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    };
    let mut reply = exchange(json!({"type":"create_session","username":user}))?;
    let mut sent = false;
    for _ in 0..10 {
        match reply["type"].as_str() {
            Some("success") => {
                let response = exchange(
                    json!({"type":"start_session","cmd":["/usr/bin/uflinux-session"],"env":[]}),
                )?;
                if response["type"] == "success" {
                    return Ok(());
                }
                break;
            }
            Some("auth_message") => {
                let answer = match reply["auth_message_type"].as_str() {
                    Some("secret") if !sent => {
                        sent = true;
                        Some(password)
                    }
                    Some("info" | "error") => None,
                    _ => break,
                };
                reply = exchange(json!({"type":"post_auth_message_response","response":answer}))?;
            }
            _ => break,
        }
    }
    Err(Error::other("greetd"))
}
