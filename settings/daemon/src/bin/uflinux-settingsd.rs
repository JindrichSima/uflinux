fn main() {
    if let Err(error) = uflinux_settings_daemon::run_headless() {
        eprintln!("uflinux-settingsd: {error}");
        std::process::exit(1);
    }
}
