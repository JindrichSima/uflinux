//! Optional, disposable display metadata. GIO still chooses visible applications,
//! resolves default handlers and authorizes launches on every run.
use super::Entry;
use gio::prelude::*;
use std::{
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::Arc,
};

const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Source {
    id: String,
    path: PathBuf,
    identity: (u64, u64, u64, i64, i64, i64, i64),
}

impl Source {
    fn new(id: String, path: PathBuf) -> Option<Self> {
        let m = path.metadata().ok()?;
        m.is_file().then(|| Self {
            id,
            path,
            identity: (
                m.dev(),
                m.ino(),
                m.len(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            ),
        })
    }
}

pub(super) struct Snapshot {
    path: PathBuf,
    fingerprint: String,
    sources: Vec<Source>,
}

impl Snapshot {
    pub fn current(apps: &[gio::AppInfo]) -> Option<Self> {
        if std::env::var("UFLINUX_START_CATALOG_CACHE").as_deref() != Ok("1") || apps.len() > 8192 {
            return None;
        }
        let mut sources = apps
            .iter()
            .map(|app| {
                let desktop = app.downcast_ref::<gio_unix::DesktopAppInfo>()?;
                Source::new(app.id()?.to_string(), desktop.filename()?)
            })
            .collect::<Option<Vec<_>>>()?;
        sources.sort_unstable();
        let context = [
            "LANG",
            "LANGUAGE",
            "LC_MESSAGES",
            "LC_COLLATE",
            "LC_ALL",
            "XDG_CURRENT_DESKTOP",
            "XDG_DATA_HOME",
            "XDG_DATA_DIRS",
            "HOME",
        ]
        .map(|name| std::env::var_os(name));
        let input = serde_json::to_vec(&(1, context, &sources)).ok()?;
        let fingerprint =
            glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &input)?.to_string();
        Some(Self {
            path: glib::user_cache_dir().join("uflinux/start-menu-v1.json"),
            fingerprint,
            sources,
        })
    }

    pub fn load(&self) -> Option<Vec<Arc<Entry>>> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .ok()?;
        let meta = file.metadata().ok()?;
        // SAFETY: geteuid has no arguments.
        if !meta.is_file()
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || meta.len() > LIMIT
        {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > LIMIT {
            return None;
        }
        let (key, entries): (String, Vec<Entry>) = serde_json::from_slice(&bytes).ok()?;
        if key != self.fingerprint || entries.len() != self.sources.len() {
            return None;
        }
        let mut ids = entries
            .iter()
            .map(|e| (e.id.as_str(), e.path.as_deref()))
            .collect::<Vec<_>>();
        ids.sort_unstable();
        if !ids.into_iter().eq(self
            .sources
            .iter()
            .map(|s| (s.id.as_str(), Some(s.path.as_path()))))
        {
            return None;
        }
        Some(entries.into_iter().map(Arc::new).collect())
    }

    pub fn save(&self, entries: &[Arc<Entry>]) {
        let refs = entries.iter().map(Arc::as_ref).collect::<Vec<_>>();
        if let Ok(bytes) = serde_json::to_vec(&(&self.fingerprint, refs))
            && bytes.len() as u64 <= LIMIT
        {
            let _ = settings_core::files::atomic(&self.path, &bytes, 0o600);
        }
    }
}

#[test]
fn rejects_stale_and_corrupt_metadata() {
    let path = std::env::temp_dir().join(glib::uuid_string_random().as_str());
    let source = std::path::Path::new("/proc/self/exe").to_owned();
    let mut snapshot = Snapshot {
        path: path.clone(),
        fingerprint: "a".into(),
        sources: vec![Source::new("one".into(), source.clone()).unwrap()],
    };
    let entry = Arc::new(Entry {
        id: "one".into(),
        path: Some(source),
        ..Default::default()
    });
    snapshot.save(&[entry.clone()]);
    assert_eq!(snapshot.load().unwrap(), [entry]);
    snapshot.fingerprint = "b".into();
    assert!(snapshot.load().is_none());
    snapshot.fingerprint = "a".into();
    snapshot.sources[0].id = "other".into();
    assert!(snapshot.load().is_none());
    std::fs::write(&path, "{").unwrap();
    assert!(snapshot.load().is_none());
    std::fs::remove_file(path).unwrap();
}
