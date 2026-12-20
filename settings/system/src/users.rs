//! Account operations are authorized against the original system-bus peer.
//! Passwords never enter the JSON protocol, the session daemon or argv.
use crate::{
    mark,
    operations::{check_permission, command},
};
use gio::prelude::*;
use settings_core::{
    Result, bus, files,
    users::{self, Change, User},
};
use std::{
    fs,
    io::Write,
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};
use zeroize::Zeroizing;

const INVALID: &str = mark("Invalid account request.");
const ACTIVE: &str = mark("This user is signed in or has running tasks. Sign them out first.");
const STALE: &str = mark("This account has changed. Reopen it and try again.");
const FAILED: &str = mark("Could not update the account. Check the user list and try again.");
const UNSAFE_HOME: &str =
    mark("The home folder cannot be moved safely. Ask an administrator to check it.");
const ARCHIVE: &str = "/home/.uflinux-removed";
static CHANGING: Mutex<()> = Mutex::new(());

pub async fn manage(
    conn: &gio::DBusConnection,
    sender: &str,
    params: glib::Variant,
    invocation: &gio::DBusMethodInvocation,
) -> Result<String> {
    let (json, handle) = params
        .get::<(String, glib::variant::Handle)>()
        .ok_or(INVALID)?;
    if json.len() > 8192 || handle.0 != 0 || sender.is_empty() {
        return Err(INVALID.into());
    }
    let change: Change = serde_json::from_str(&json).map_err(|_| INVALID)?;
    let fd = invocation
        .message()
        .unix_fd_list()
        .filter(|l| l.length() == 1)
        .ok_or(INVALID)?
        .get(0)
        .map_err(|_| INVALID)?;
    let caller = bus::call(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixUser",
        Some(&(sender,).to_variant()),
    )
    .await?
    .get::<(u32,)>()
    .ok_or(INVALID)?
    .0;
    if !matches!(&change, Change::Password { user } if user.uid == caller) {
        check_permission(conn, sender, "org.uflinux.settings.manage-users").await?;
    }
    if let Change::Remove { user, .. } = &change {
        let sessions = bus::call(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "ListSessions",
            None,
        )
        .await?;
        type Session = (String, u32, String, String, glib::variant::ObjectPath);
        let (sessions,) = sessions.get::<(Vec<Session>,)>().ok_or(FAILED)?;
        if sessions.iter().any(|session| session.1 == user.uid) {
            return Err(ACTIVE.into());
        }
    }
    gio::spawn_blocking(move || {
        let _lock = CHANGING
            .try_lock()
            .map_err(|_| mark("Another account change is in progress."))?;
        // One already queued datagram. Never block on an untrusted sender or read arbitrary files.
        let mut secret = Zeroizing::new([0u8; 8194]);
        let n = unsafe {
            libc::recv(
                fd.as_raw_fd(),
                secret.as_mut_ptr().cast(),
                secret.len(),
                libc::MSG_DONTWAIT | libc::MSG_TRUNC,
            )
        };
        if n < 1 || n as usize >= secret.len() {
            return Err(INVALID.into());
        }
        let (old, new) = std::str::from_utf8(&secret[..n as usize])
            .map_err(|_| INVALID)?
            .split_once('\0')
            .ok_or(INVALID)?;
        apply(change, caller, old, new)
    })
    .await
    .map_err(|_| FAILED)?
}

fn apply(change: Change, caller: u32, old: &str, new: &str) -> Result<String> {
    let accounts = users::local()?;
    let user = match &change {
        Change::Create { login, name, admin } => {
            if !users::valid_login(login) || !users::valid_name(name) || !users::valid_password(new)
            {
                return Err(INVALID.into());
            }
            migrate_grants()?;
            create(login, name, *admin, new)?;
            return Ok(String::new());
        }
        Change::Password { user } | Change::Edit { user, .. } | Change::Remove { user, .. } => user,
    };
    if !users::valid_login(&user.login)
        || !accounts.contains(user)
        || accounts
            .iter()
            .filter(|u| u.uid == user.uid || u.login == user.login)
            .count()
            != 1
    {
        return Err(STALE.into());
    }
    match &change {
        Change::Password { .. } => {
            if !users::valid_password(new) {
                return Err(INVALID.into());
            }
            if user.uid == caller {
                own_password(&user.login, old, new)?;
            } else {
                reset(&user.login, new)?;
            }
        }
        Change::Edit { name, admin, .. } => {
            if !users::valid_name(name) {
                return Err(INVALID.into());
            }
            let mut args = vec![];
            if *admin != user.admin {
                if !admin {
                    check_demote(user, caller, &accounts)?;
                }
                migrate_grants()?;
                args.extend([if *admin { "-a" } else { "-r" }, "-G", "wheel"]);
            }
            if *name != user.name {
                args.extend(["-c", name]);
            }
            if !args.is_empty() {
                args.push(&user.login);
                command("/usr/sbin/usermod", &args, 15).map_err(|_| FAILED)?;
                if !users::local()?
                    .iter()
                    .any(|u| u.uid == user.uid && u.name == *name && u.admin == *admin)
                {
                    return Err(FAILED.into());
                }
            }
        }
        Change::Remove { delete_files, .. } => {
            check_demote(user, caller, &accounts)?;
            migrate_grants()?;
            return remove(user, *delete_files);
        }
        Change::Create { .. } => unreachable!(),
    }
    Ok(String::new())
}

fn own_password(login: &str, current: &str, next: &str) -> Result<()> {
    unsafe extern "C" {
        fn uflinux_change_password(
            user: *const libc::c_char,
            current: *const libc::c_char,
            next: *const libc::c_char,
        ) -> libc::c_int;
    }
    fn terminated(value: &str) -> Zeroizing<Vec<u8>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(value.len() + 1));
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
        bytes
    }
    let login = terminated(login);
    let current = terminated(current);
    let next = terminated(next);
    if unsafe {
        uflinux_change_password(
            login.as_ptr().cast(),
            current.as_ptr().cast(),
            next.as_ptr().cast(),
        )
    } == 1
    {
        Ok(())
    } else {
        Err(
            mark("Could not change your password. Check your current password and try again.")
                .into(),
        )
    }
}

fn reset(login: &str, password: &str) -> Result<()> {
    let mut child = Command::new("/usr/sbin/chpasswd")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let sent = writeln!(child.stdin.take().ok_or(FAILED)?, "{login}:{password}");
    let status = child.wait().map_err(|_| FAILED)?;
    if sent.is_err() || !status.success() {
        return Err(mark("The new password was rejected.").into());
    }
    Ok(())
}

// Shadow can reuse the most recently deleted UID. Keep retained files associated
// only with their former owner, even if an administrator later restores them.
fn available_uid(passwd: &str, retained: impl Iterator<Item = u32>) -> Result<u32> {
    let used: std::collections::BTreeSet<u32> = passwd
        .lines()
        .filter_map(|line| line.split(':').nth(2)?.parse().ok())
        .chain(retained)
        .collect();
    (1000..60000)
        .find(|uid| !used.contains(uid))
        .ok_or_else(|| FAILED.into())
}

fn archive_dir() -> Result<Option<fs::ReadDir>> {
    match fs::symlink_metadata(ARCHIVE) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o077 == 0 => {
            fs::read_dir(ARCHIVE)
                .map(Some)
                .map_err(|_| UNSAFE_HOME.into())
        }
        _ => Err(UNSAFE_HOME.into()),
    }
}

fn create(login: &str, name: &str, admin: bool, password: &str) -> Result<()> {
    let parent = fs::symlink_metadata("/home").map_err(|_| UNSAFE_HOME)?;
    if !parent.is_dir() || parent.uid() != 0 || parent.mode() & 0o022 != 0 {
        return Err(UNSAFE_HOME.into());
    }
    let path = Path::new("/home").join(login);
    let passwd = fs::read_to_string("/etc/passwd").map_err(|_| FAILED)?;
    if !matches!(fs::symlink_metadata(&path), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        || passwd.lines().any(|l| l.split(':').next() == Some(login))
    {
        return Err(mark("That username or home folder already exists.").into());
    }
    let mut retained = Vec::new();
    if let Some(archives) = archive_dir()? {
        for entry in archives {
            let metadata = entry.and_then(|e| e.metadata()).map_err(|_| UNSAFE_HOME)?;
            retained.push(metadata.uid());
        }
    }
    let uid = available_uid(&passwd, retained.into_iter())?.to_string();
    let group = fs::read_to_string("/etc/group").map_err(|_| FAILED)?;
    let mut groups = vec!["netdev"];
    for g in ["lp", "scanner"] {
        if group.lines().any(|l| l.split(':').next() == Some(g)) {
            groups.push(g);
        }
    }
    if admin {
        groups.push("wheel");
    }
    // Create locked. Do not enable sign-in until all group and home setup has succeeded.
    command(
        "/usr/sbin/useradd",
        &[
            "-m",
            "-N",
            "-g",
            "users",
            "-G",
            &groups.join(","),
            "-s",
            "/bin/ash",
            "-c",
            name,
            "-d",
            path.to_str().ok_or(INVALID)?,
            "-K",
            "HOME_MODE=0700",
            "-K",
            "UID_MAX=59999",
            "-u",
            &uid,
            login,
        ],
        20,
    )
    .map_err(|_| FAILED)?;
    if let Err(error) = reset(login, password) {
        command("/usr/sbin/userdel", &["-r", login], 20).map_err(|_| FAILED)?;
        return Err(error);
    }
    Ok(())
}

fn check_demote(user: &User, caller: u32, accounts: &[User]) -> Result<()> {
    check_access(user, caller, accounts, |login| {
        unsafe extern "C" {
            fn uflinux_account_available(login: *const libc::c_char) -> libc::c_int;
        }
        let Ok(name) = std::ffi::CString::new(login) else {
            return false;
        };
        command("/usr/bin/passwd", &["-S", login], 5)
            .is_ok_and(|s| s.split_ascii_whitespace().nth(1) == Some("P"))
            && unsafe { uflinux_account_available(name.as_ptr()) == 1 }
    })
}

fn check_access(
    user: &User,
    caller: u32,
    accounts: &[User],
    usable: impl Fn(&str) -> bool,
) -> Result<()> {
    if user.uid == caller {
        return Err(mark(
            "You cannot remove your account or give up your own administrator access.",
        )
        .into());
    }
    if user.admin
        && !accounts.iter().any(|u| {
            u.admin && u.uid != user.uid && users::valid_login(&u.login) && usable(&u.login)
        })
    {
        return Err(mark("Keep at least one administrator who can sign in.").into());
    }
    Ok(())
}

// Replace only the exact rules written by UFlinux's older OOBE and device images.
// Locally authored policy files are outside the Users page's ownership.
fn migrate_grants() -> Result<()> {
    for path in [
        "/etc/sudoers.d/uflinux-owner",
        "/etc/sudoers.d/uflinux-user",
        "/etc/doas.d/uflinux-user.conf",
    ] {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(FAILED.into()),
        };
        if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(FAILED.into());
        }
        let text = fs::read_to_string(path).map_err(|_| FAILED)?;
        if let Some((new, mode)) = replacement_grant(path, &text) {
            files::atomic(Path::new(path), new.as_bytes(), mode)?;
        }
    }
    Ok(())
}

fn replacement_grant(path: &str, text: &str) -> Option<(&'static str, u32)> {
    if path.ends_with(".conf") {
        (text == "permit persist user as root\n")
            .then_some(("permit persist :wheel as root\n", 0o600))
    } else {
        text.strip_suffix(" ALL=(ALL:ALL) ALL\n")
            .filter(|login| {
                users::valid_login(login) && (path.ends_with("-owner") || *login == "user")
            })
            .map(|_| ("%wheel ALL=(ALL:ALL) ALL\n", 0o440))
    }
}

fn active(uid: u32) -> Result<bool> {
    // Also cover remote sessions and running jobs without an elogind seat.
    for entry in fs::read_dir("/proc").map_err(|_| FAILED)? {
        let entry = entry.map_err(|_| FAILED)?;
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        match fs::read_to_string(entry.path().join("status")) {
            Ok(info)
                if info
                    .lines()
                    .filter_map(|line| line.strip_prefix("Uid:"))
                    .any(|ids| ids.split_whitespace().any(|id| id.parse() == Ok(uid))) =>
            {
                return Ok(true);
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(FAILED.into()),
            _ => {}
        }
    }
    Ok(false)
}

fn home_for(user: &User) -> Result<PathBuf> {
    let expected = Path::new("/home").join(&user.login);
    let passwd = fs::read_to_string("/etc/passwd").map_err(|_| FAILED)?;
    let mut matched = false;
    for line in passwd.lines() {
        let fields: Vec<_> = line.split(':').collect();
        if fields.len() != 7 {
            continue;
        }
        let home = Path::new(fields[5]);
        if fields[0] == user.login && fields[2].parse() == Ok(user.uid) && home == expected {
            matched = true;
        } else if home.starts_with(&expected) || fields[2].parse() == Ok(user.uid) {
            return Err(UNSAFE_HOME.into());
        }
    }
    let parent = fs::symlink_metadata("/home").map_err(|_| UNSAFE_HOME)?;
    if !matched || !parent.is_dir() || parent.uid() != 0 || parent.mode() & 0o022 != 0 {
        return Err(UNSAFE_HOME.into());
    }
    let meta = fs::symlink_metadata(&expected).map_err(|_| UNSAFE_HOME)?;
    if !meta.is_dir()
        || meta.uid() != user.uid
        || fs::read_to_string("/proc/self/mountinfo")
            .map_err(|_| UNSAFE_HOME)?
            .lines()
            .filter_map(|l| l.split_whitespace().nth(4))
            .any(|p| Path::new(p).starts_with(&expected))
    {
        return Err(UNSAFE_HOME.into());
    }
    Ok(expected)
}

fn remove(user: &User, delete_files: bool) -> Result<String> {
    if active(user.uid)? {
        return Err(ACTIVE.into());
    }
    let home = home_for(user)?;
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(ARCHIVE)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(UNSAFE_HOME.into());
    }
    archive_dir()?.ok_or(UNSAFE_HOME)?;
    let archive = Path::new(ARCHIVE).join(format!(
        "{}-{}-{}",
        user.login,
        user.uid,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::rename(&home, &archive).map_err(|_| UNSAFE_HOME)?;
    if command("/usr/sbin/userdel", &[&user.login], 20).is_err() {
        // A tool may fail after removing the account. Never restore its home
        // into a namespace where another account could already own the name.
        if users::local()?.contains(user) && !home.try_exists().unwrap_or(true) {
            fs::rename(&archive, &home).map_err(|_| UNSAFE_HOME)?;
        }
        return Err(FAILED.into());
    }
    if delete_files {
        fs::remove_dir_all(&archive).map_err(|_| {
            mark("The user was removed, but some files remain in /home/.uflinux-removed/.")
        })?;
        Ok(String::new())
    } else {
        Ok(archive.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_home_owners_are_not_reassigned() {
        let passwd = "root:x:0:0::/:/bin/ash\nalex:x:1000:100::/home/alex:/bin/ash\nother:x:1002:100::/:/sbin/nologin";
        assert_eq!(
            available_uid(passwd, [1001, 1003].into_iter()).unwrap(),
            1004
        );
    }

    #[test]
    fn current_and_last_administrator_are_protected() {
        let a = User {
            uid: 1000,
            admin: true,
            login: "alice".into(),
            ..Default::default()
        };
        let mut b = User {
            uid: 1001,
            admin: true,
            login: "bob".into(),
            ..Default::default()
        };
        assert!(check_access(&a, 1000, &[a.clone(), b.clone()], |_| true).is_err());
        assert!(check_access(&a, 1002, &[a.clone(), b.clone()], |_| false).is_err());
        assert!(check_access(&a, 1002, &[a.clone(), b.clone()], |login| login == "bob").is_ok());
        b.admin = false;
        assert!(check_access(&a, 1002, &[a.clone(), b.clone()], |_| true).is_err());
        assert!(check_access(&b, 1002, &[], |_| false).is_ok());
        assert!(check_access(&b, 1001, &[], |_| true).is_err());
    }
    #[test]
    fn only_migrate_uflinux_generated_grants() {
        let owner = "/etc/sudoers.d/uflinux-owner";
        assert_eq!(
            replacement_grant(owner, "alice ALL=(ALL:ALL) ALL\n"),
            Some(("%wheel ALL=(ALL:ALL) ALL\n", 0o440))
        );
        assert_eq!(
            replacement_grant(
                "/etc/doas.d/uflinux-user.conf",
                "permit persist user as root\n"
            ),
            Some(("permit persist :wheel as root\n", 0o600))
        );
        for rule in [
            "alice ALL=(ALL:ALL) ALL\n# custom\n",
            "%wheel ALL=(ALL:ALL) ALL\n",
            "alice ALL=(ALL) NOPASSWD: ALL\n",
        ] {
            assert!(replacement_grant(owner, rule).is_none());
        }
        assert!(
            replacement_grant("/etc/sudoers.d/uflinux-user", "alice ALL=(ALL:ALL) ALL\n").is_none()
        );
    }
}
