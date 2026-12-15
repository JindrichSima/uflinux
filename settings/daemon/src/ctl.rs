#[path = "session/migration.rs"]
mod migration;
use glib::variant::ToVariant;
use settings_core::{bus, *};
use std::io::{Read, Write};

fn main() {
    gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    let _ = gettextrs::bindtextdomain(
        "uflinux-settings",
        option_env!("LOCALEDIR").unwrap_or("/usr/share/locale"),
    );
    let _ = gettextrs::bind_textdomain_codeset("uflinux-settings", "UTF-8");

    if let Err(e) = run() {
        eprintln!("{}", tr(&e));
        std::process::exit(1);
    }
}
async fn execute_system(operation: &SystemAction) -> Result<String> {
    let request = serde_json::to_string(operation).map_err(|_| "Cannot encode system operation")?;
    let connection = gio::bus_get_future(gio::BusType::System)
        .await
        .map_err(|e| e.to_string())?;
    let reply = bus::call_with_timeout(
        &connection,
        SYSTEM_NAME,
        SYSTEM_PATH,
        SYSTEM_NAME,
        "Execute",
        Some(&(request,).to_variant()),
        bus::timeout_for_system(operation),
    )
    .await?;
    reply
        .get::<(String,)>()
        .map(|(raw,)| raw)
        .ok_or_else(|| "Invalid system reply".into())
}

/// Run once in a newly-created account, after locale and XDG initialization.
/// Skip disabled XDG folders, and never replace an existing file or symlink.
fn seed_home() -> Result<()> {
    use glib::UserDirectory::{Music, Pictures, Templates, Videos};
    use std::{fs, path::Path};
    let home = glib::home_dir();
    let marker = home.join(".uflinux-seed");
    if !marker.is_file() {
        return Ok(());
    }
    let source = Path::new("/usr/share/uflinux/samples");
    let mut failed = false;
    for (kind, file, label) in [
        (Pictures, "Road.webp", "Road.webp".into()),
        (Pictures, "ColdWarm.webp", "ColdWarm.webp".into()),
        (Music, "Carefree.opus", "Carefree.opus".into()),
        (Music, "DreamCulture.opus", "Dream Culture.opus".into()),
        (Videos, "BellevueCanyon.mp4", "Bellevue Canyon.mp4".into()),
        (Templates, "blank.txt", tr("Text Document")),
        (Templates, "blank.md", tr("Markdown Document")),
        (Templates, "blank.html", tr("Web Page")),
        (Templates, "blank.csv", tr("CSV Table")),
        (Templates, "blank.json", tr("JSON Document")),
        (Templates, "blank.sh", tr("Shell Script")),
        (Templates, "blank.odt", tr("OpenDocument Text")),
        (Templates, "blank.ods", tr("OpenDocument Spreadsheet")),
        (Templates, "blank.odp", tr("OpenDocument Presentation")),
    ] {
        let Some(dir) = glib::user_special_dir(kind) else { continue };
        if !dir.is_absolute() || dir == home || label.contains('/') {
            continue;
        }
        let name = if kind == Templates {
            format!("{}.{}", label, &file[6..])
        } else {
            label
        };
        let result = (|| -> std::io::Result<()> {
            let mut input = fs::File::open(source.join(file))?;
            fs::create_dir_all(&dir)?;
            let target = dir.join(name);
            let mut output = fs::File::create_new(&target)?;
            if let Err(e) = std::io::copy(&mut input, &mut output) {
                let _ = fs::remove_file(target);
                return Err(e);
            }
            Ok(())
        })();
        if let Err(e) = result && e.kind() != std::io::ErrorKind::AlreadyExists {
            eprintln!("{file}: {e}");
            failed = true;
        }
    }
    if !failed {
        fs::remove_file(marker).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("seed-home") {
        return seed_home();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Called before D-Bus starts. Emit only known fields from validated preferences.
    if args.first().map(String::as_str) == Some("session-locale") {
        let p: uflinux_locale::Preferences =
            files::read_json(&files::config_dir().join("localization.json"));
        if p.validate() {
            if !p.locale.is_empty() {
                println!("LANG={}", p.locale);
            }
            if !p.region.is_empty() {
                println!("REGION={}", p.region);
            }
            if !p.keyboard.is_empty() {
                println!("LAYOUT={}\nVARIANT={}", p.keyboard, p.variant);
            }
        }
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("message-language") {
        if let Some(locale) = args.get(1).filter(|locale| uflinux_locale::valid(locale)) {
            let language = uflinux_locale::Language::from_code(locale);
            println!("{}", language.catalog_codes().join(":"));
        }
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("renderer") {
        println!("{}", std::env::var("UFLINUX_RENDERER").unwrap_or_else(|_| "Pila / OpenGL ES".into()));
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("migrate-pila") {
        migration::run()?;
        // Install the session keyboard above migrated Labwc settings and
        // below the personal Pila configuration. Never touch personal files.
        let path = files::config_dir().with_file_name("pila/uflinux-preferences.toml");
        let previous = std::fs::read_to_string(&path).unwrap_or_default();
        let previews = previous
            .lines()
            .find(|line| line.starts_with("switcher-previews = "))
            .unwrap_or("switcher-previews = true");
        let text = files::pila_preferences(previews);
        if text != previous {
            files::atomic(&path, text.as_bytes(), 0o600)?;
        }
        return Ok(());
    }
    // A boot policy command run through doas can come from a machine without
    // a desktop session. The system service authorizes and applies the change,
    // and a running desktop watches the policy file for updates.
    let system_boot = matches!(
        args.first().map(String::as_str),
        Some("boot-menu" | "mitigations")
    ) && unsafe { libc::geteuid() } == 0;
    if !system_boot && args.first().map(String::as_str) != Some("system-request") {
        bus::adopt_caller_bus();
    }
    glib::MainContext::default().block_on(async {
        if args.first().map(String::as_str)==Some("system-request") {
            let mut raw=String::new();std::io::stdin().lock().take(MAX_REQUEST as u64+1).read_to_string(&mut raw).map_err(|e|e.to_string())?;
            if raw.len()>MAX_REQUEST{return Err(crate::tr("Request too large"));}
            let operation: SystemAction=serde_json::from_str(&raw).map_err(|_|"Invalid typed system request")?;
            println!("{}", execute_system(&operation).await?);
            return Ok(());
        }
        let number=|| args.get(1).ok_or(crate::tr("Missing value"))?.parse::<f64>().map_err(|_|"Invalid value".to_string());
        let enabled=||match args.get(1).map(String::as_str){Some("on")=>Ok(true),Some("off")=>Ok(false),_=>Err(crate::tr("Choose on or off"))};
        let action=match args.first().map(String::as_str) {
            Some("status")=> { println!("{}",bus::session("GetState",None).await?); return Ok(()); }
            Some("brightness")=>Action::AdjustBrightness{delta:number()?},
            Some("volume")=>Action::AdjustVolume{delta:number()?},
            Some("mute")=>Action::ToggleMute { input: false },
            Some("mic-mute")=>Action::ToggleMute { input: true },
            Some("network")=>Action::Networking{enabled:enabled()?},
            Some("bluetooth") => {
                let device=|| args.get(2).cloned().ok_or(crate::tr("Specify a Bluetooth device path"));
                match args.get(1).map(String::as_str) {
                    Some("status")|None=>{let state: Snapshot=serde_json::from_str(&bus::session("GetState",None).await?).map_err(|_|"Invalid state")?;
                        println!("{}",serde_json::to_string_pretty(&state.bluetooth).unwrap());return Ok(())},
                    Some("on"|"off")=>Action::BluetoothPower{enabled:enabled()?},
                    Some("scan")=>Action::BluetoothScan{},
                    Some("stop")=>Action::BluetoothStopScan{},
                    Some("pair")=>Action::BluetoothPair{device:device()?},
                    Some("connect")=>Action::BluetoothConnect{device:device()?},
                    Some("disconnect")=>Action::BluetoothDisconnect{device:device()?},
                    Some("refresh")=>Action::BluetoothRefresh{device:device()?},
                    Some("forget")=>Action::BluetoothUnpair{device:device()?},
                    Some("set")=>Action::BluetoothControl{device:device()?,id:args.get(3).ok_or(crate::tr("Missing control"))?.clone(),value:args.get(4).ok_or(crate::tr("Missing value"))?.clone()},
                    _=>return Err(crate::tr("Use bluetooth status|on|off|scan|stop|pair|connect|disconnect|forget|refresh|set"))
                }
            },
            Some("wifi")=>Action::Wifi{enabled:enabled()?},
            Some("scan")=>Action::Scan {},
            Some("vpn") if args.get(1).map(String::as_str)==Some("start")=>Action::VpnActivate {},
            Some("power-profile")=>Action::SetPowerProfile{profile:PowerProfile::parse(args.get(1).ok_or(crate::tr("Choose a power profile"))?)?},
            Some("mitigations")=>match args.get(1).map(String::as_str){
                Some("status")=>Action::System{operation:SystemAction::BootStatus {}},
                Some("on")|Some("off")=>Action::System{operation:SystemAction::SetMitigations{enabled:enabled()?}},
                _=>return Err(crate::tr("Usage: uflinux-settingsctl mitigations status|on|off")),
            },
            Some("boot-menu")=>match args.get(1).map(String::as_str){
                Some("status")=>Action::System{operation:SystemAction::BootStatus {}},
                Some("show")=>Action::System{operation:SystemAction::SetBootMenu{visible:true}},
                Some("hide")=>Action::System{operation:SystemAction::SetBootMenu{visible:false}},
                _=>return Err(crate::tr("Usage: uflinux-settingsctl boot-menu status|show|hide")),
            },
            Some("request")=> {
                // Automation uses stdin, never a password-bearing command argument.
                let mut input=String::new();
                std::io::stdin().lock().take(MAX_REQUEST as u64+1).read_to_string(&mut input).map_err(|e|e.to_string())?;
                if input.len()>MAX_REQUEST {return Err(crate::tr("Request too large"));}
                serde_json::from_str(&input).map_err(|_|"Invalid typed request".to_string())?
            }
            _=>return Err(crate::tr("Usage: uflinux-settingsctl status|renderer|volume DELTA|brightness DELTA|mute|mic-mute|power-profile power-saver/balanced/performance|mitigations status/on/off|boot-menu status/show/hide|network on/off|wifi on/off|scan|bluetooth status|vpn start|request|system-request < request.json")),
        };
        if system_boot
            && let Action::System { operation } = &action
        {
            println!("{}", execute_system(operation).await?);
            return Ok(());
        }
        let result=bus::execute(&action).await?;
        writeln!(std::io::stdout(),"{result}").map_err(|e|e.to_string())
    })
}

fn tr(message: &str) -> String {
    if message.is_empty() { return String::new(); }
    gettextrs::dgettext("uflinux-settings", message)
}
