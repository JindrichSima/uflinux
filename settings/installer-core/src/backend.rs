//! Process, progress, redaction and locking shared by the two privileged entry points.
use super::{Event, Language, STAGES, VERSION, mark};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Command, Stdio};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn request() -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    io::stdin()
        .lock()
        .take(65_537)
        .read_until(b'\n', &mut raw)?;
    if raw.len() > 65_536 {
        return Err(mark("Installer request too large").into());
    }
    Ok(raw)
}

pub fn event(kind: &str, message: &str) {
    // Cleanup must continue even if the frontend has disconnected.
    let mut out = io::stdout().lock();
    let _ = serde_json::to_writer(
        &mut out,
        &Event {
            version: VERSION,
            event: kind.into(),
            message: message.into(),
            progress: None,
        },
    );
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

pub fn text(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

pub fn clean_log_line(line: &[u8], secret: &str) -> String {
    let decoded = String::from_utf8_lossy(line);
    let message = if secret.is_empty() {
        decoded.into_owned()
    } else {
        decoded.replace(secret, "[redacted]")
    };
    message
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(1024)
        .collect()
}

pub fn run(
    program: &str,
    args: &[&str],
    input: Option<&[u8]>,
    secret: &str,
    language: Option<Language>,
) -> Result<()> {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg("exec 2>&1; exec \"$@\"")
        .arg("uflinux-installer")
        .arg(program)
        .args(args);
    if let Some(language) = language {
        command.env(
            "UFLINUX_INSTALL_LANGUAGES",
            language.catalog_codes().join(":"),
        );
    }
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let interactive = input.is_some() && language.is_some();
    let mut pipe = child.stdin.take();
    if let Some(bytes) = input {
        let stdin = pipe.as_mut().expect("piped stdin");
        stdin.write_all(bytes)?;
        if interactive {
            stdin.write_all(b"\n")?;
        }
    }
    if !interactive {
        pipe = None;
    }
    let mut log = BufReader::new(child.stdout.take().expect("piped stdout"));
    let mut line = Vec::new();
    loop {
        line.clear();
        // Drain one physical line with bounded memory. Oversized lines are discarded whole.
        let mut oversized = false;
        let mut read = false;
        loop {
            let buffer = log.fill_buf()?;
            if buffer.is_empty() {
                break;
            }
            read = true;
            let end = buffer.iter().position(|&b| b == b'\n');
            let count = end.map_or(buffer.len(), |i| i + 1);
            oversized |= line.len() + count > 8192;
            if !oversized {
                line.extend_from_slice(&buffer[..count]);
            }
            log.consume(count);
            if end.is_some() {
                break;
            }
        }
        if !read {
            break;
        }
        if oversized {
            continue;
        }
        if interactive
            && let Some(data) = line.strip_prefix(b"UFLINUX-EVENT ")
            && let Ok(mut item) = serde_json::from_slice::<Event>(data)
            && (matches!(
                item.event.as_str(),
                "retry" | "skipped" | "network-transfer-failed"
            ) || (item.event == "progress"
                && item
                    .progress
                    .as_ref()
                    .is_some_and(|p| p.percent < 100 && p.stage < STAGES.len())))
        {
            item.version = VERSION;
            let _ = writeln!(io::stdout().lock(), "{}", serde_json::to_string(&item)?);
            if item.event == "retry" {
                let mut answer = String::new();
                io::stdin().lock().take(16).read_line(&mut answer)?;
                let action = if answer.trim() == "retry" {
                    "retry"
                } else {
                    "skip"
                };
                writeln!(pipe.as_mut().expect("interactive input"), "{action}")?;
            }
            continue;
        }
        let message = clean_log_line(&line, secret);
        if !message.is_empty() {
            event("log", &message);
        }
    }
    let status = child.wait()?;

    if !status.success() {
        return Err(format!("{program} failed ({status})").into());
    }
    Ok(())
}

pub fn lock() -> Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open("/run/uflinux-install.lock")?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(mark("Another UFlinux installation is already running").into());
    }
    Ok(file)
}
