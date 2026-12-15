//! This entry point accepts only personal preferences for a pending setup.
use uflinux_installer_core::{Language, SetupRequest, backend::*, pending};

fn apply() -> Result<()> {
    if std::env::args().skip(1).ne(["--apply"]) || unsafe { libc::geteuid() } != 0 || !pending() {
        return Err(mark("Setup is not pending").into());
    }
    let setup: SetupRequest = serde_json::from_slice(&request()?)?;
    setup.validate(&text("apk", &["--print-arch"])?)?;
    let _lock = lock()?;
    run(
        "/usr/libexec/uflinux-oobe-apply",
        &[],
        Some(&serde_json::to_vec(&setup)?),
        &setup.account.password,
        Some(Language::from_code(&setup.locale)),
    )?;
    event("complete", mark("Setup complete"));
    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(error) = apply() {
        event("error", &error.to_string());
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

const fn mark(s: &str) -> &str {
    s
}
