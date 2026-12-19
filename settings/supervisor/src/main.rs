//! Keep the normal autostart supervisor free of GUI and D-Bus libraries.
fn main() -> std::process::ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        return std::process::ExitCode::FAILURE;
    };
    let desktop = exe.with_file_name("uflinux-desktop");
    std::process::ExitCode::from(uflinux_supervisor::run(&desktop, false, |_| true) as u8)
}
