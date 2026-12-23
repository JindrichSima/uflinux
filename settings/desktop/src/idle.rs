//! One idle listener per local graphical session. Rebuild only when its policy changes.
use settings_core::power::IdlePolicy;
use std::cell::RefCell;
use std::path::Path;

#[derive(Default)]
pub struct Idle {
    running: RefCell<Option<([u16; 3], gio::Subprocess)>>,
}

impl Idle {
    pub fn update(&self, policy: &IdlePolicy, battery: bool) {
        if std::env::var("UFLINUX_RDS_SESSION").as_deref() == Ok("1")
            || std::env::var_os("UFLINUX_COMPOSITOR_PID").is_none()
            || !Path::new("/usr/bin/swayidle").exists()
        {
            return;
        }
        let live = Path::new("/run/uflinux-live").exists();
        let mut times = policy.timers(battery);
        if live {
            times[2] = 0;
        }
        let mut running = self.running.borrow_mut();
        if running.as_ref().is_some_and(|(active, _)| *active == times) {
            return;
        }
        if live && times == [0; 3] {
            if let Some((_, child)) = running.take() {
                child.send_signal(libc::SIGTERM);
            }
            return;
        }
        let mut args = vec!["/usr/bin/swayidle".to_owned(), "-w".into()];
        if !live {
            args.extend(["lock", "/usr/libexec/uflinux-lock"].map(String::from));
        }
        let power = {
            (
                "gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 --method org.uflinux.Compositor1.Power false",
                "gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 --method org.uflinux.Compositor1.Power true",
            )
        };
        for (minutes, (action, resume)) in times.into_iter().zip([
            (
                "brightnessctl -c backlight -s set 10%-",
                "brightnessctl -c backlight -r",
            ),
            power,
            ("loginctl suspend", ""),
        ]) {
            if minutes == 0 {
                continue;
            }
            args.extend([
                "timeout".into(),
                (u32::from(minutes) * 60).to_string(),
                action.into(),
            ]);
            if !resume.is_empty() {
                args.extend(["resume".into(), resume.into()]);
            }
        }
        let argv = args.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>();
        match gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
            Ok(child) => {
                if let Some((_, old)) = running.replace((times, child)) {
                    old.send_signal(libc::SIGTERM);
                }
            }
            Err(error) => eprintln!("Cannot start idle manager: {error}"),
        }
    }
}

impl Drop for Idle {
    fn drop(&mut self) {
        if let Some((_, child)) = self.running.get_mut().take() {
            child.send_signal(libc::SIGTERM);
        }
    }
}
