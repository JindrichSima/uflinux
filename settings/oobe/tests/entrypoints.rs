use std::process::Command;
use uflinux_installer_core::{Language, catalog_domain, translate, use_setup_catalog};

#[test]
fn setup_has_no_live_installer_operations() {
    for argument in [
        "--install",
        "--discover",
        "--apply-mounted",
        "--boot-console",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_uflinux-oobe-backend"))
            .arg(argument)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(reply["event"], "error");
    }
}

#[test]
fn setup_uses_its_own_catalog_and_switches_language() {
    use_setup_catalog();
    assert_eq!(catalog_domain(), "uflinux-oobe");
    let english = Language::from_code("en");
    let czech = Language::from_code("cs_CZ.UTF-8");
    assert_eq!(translate("Get Started", english), "Get Started");
    if option_env!("LOCALEDIR").is_some() {
        assert_eq!(translate("Get Started", czech), "Začít");
        assert_eq!(translate("Finish setup", czech), "Dokončit nastavení");
    }
    assert_eq!(
        translate("Unknown setup message", czech),
        "Unknown setup message"
    );
    assert_eq!(translate("Finish setup", english), "Finish setup");
}
