//! Only distribution wallpapers are eligible. No path crosses IPC.
use super::Key;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

const LIMIT: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 8;

pub(super) fn eligible(path: &str) -> bool {
    matches!(
        path.strip_prefix("/usr/share/backgrounds/uflinux/"),
        Some(
            "ColdWarm.jpg"
                | "Dark_Ivy.jpg"
                | "Endless-shapes.jpg"
                | "Road.jpg"
                | "Symbolics-1.jpg"
                | "Symbolics-2.jpg"
        )
    ) && std::env::var("UFLINUX_WALLPAPER_CACHE").as_deref() != Ok("0")
}

fn copy_and_hash(file: &File, len: u64, prefix: &[u8], mut output: impl Write) -> Option<String> {
    let mut sha = glib::Checksum::new(glib::ChecksumType::Sha256)?;
    sha.update(prefix);
    let mut buf = [0; 32768];
    let mut input = file.take(len + 1);
    let mut count = 0;
    loop {
        let n = input.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        if count + n as u64 > len {
            return None;
        }
        output.write_all(&buf[..n]).ok()?;
        sha.update(&buf[..n]);
        count += n as u64;
    }
    if count != len {
        return None;
    }
    Some(sha.string()?.to_string())
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()
}

pub(super) struct Cache {
    dir: PathBuf,
    pub key: String,
    len: u64,
    _lock: File,
}

impl Cache {
    pub fn new(key: &Key, color: &str) -> Option<Self> {
        let (file, fit, w, h) = key;
        if !eligible(file)
            || !(1..=4096).contains(w)
            || !(1..=4096).contains(h)
            || Path::new("/run/uflinux-live").exists()
        {
            return None;
        }
        let source = open(Path::new(file))?;
        let meta = source.metadata().ok()?;
        if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 || meta.len() > LIMIT {
            return None;
        }
        let dir = glib::user_cache_dir().join("uflinux/wallpapers");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .ok()?;
        let lock = open(&dir)?;
        let info = lock.metadata().ok()?;
        // SAFETY: the directory fd remains live and stat is read only after success.
        unsafe {
            let mut stat = std::mem::MaybeUninit::uninit();
            if !info.is_dir()
                || info.uid() != libc::geteuid()
                || info.mode() & 0o077 != 0
                || libc::fstatfs(lock.as_raw_fd(), stat.as_mut_ptr()) != 0
                || matches!(stat.assume_init().f_type as u64, 0x01021994 | 0x858458f6)
                || libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) != 0
            {
                return None;
            }
        }
        let prefix = serde_json::to_vec(&("xrgb-v1", file, fit, color, w, h)).ok()?;
        let key = copy_and_hash(&source, meta.len(), &prefix, std::io::sink())?;
        Some(Self {
            dir,
            key,
            len: (*w as u64) * (*h as u64) * 4,
            _lock: lock,
        })
    }

    /// The caller discards the entire staging file on any failure.
    pub fn copy_pixels(&self, output: impl Write) -> Option<()> {
        let prefix = format!("{}-", self.key);
        for entry in fs::read_dir(&self.dir).ok()?.flatten() {
            let name = entry.file_name();
            let Some(token) = name
                .to_str()
                .and_then(|n| n.strip_prefix(&prefix))
                .and_then(|n| n.strip_suffix(".xrgb"))
            else {
                continue;
            };
            if !hex(token) {
                continue;
            }
            let file = open(&entry.path())?;
            let meta = file.metadata().ok()?;
            if !meta.is_file()
                || meta.len() != self.len
                || meta.mode() & 0o077 != 0
                || copy_and_hash(&file, self.len, &[], output)? != token
            {
                return None;
            }
            let _ = file.set_modified(std::time::SystemTime::now());
            return Some(());
        }
        None
    }

    pub fn store(&self, token: &str, data: &[u8]) -> Option<()> {
        if data.len() as u64 != self.len || self.len > LIMIT || !hex(token) {
            return None;
        }
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.dir).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let Some((key, hash)) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".xrgb"))
                .and_then(|s| s.split_once('-'))
            else {
                continue;
            };
            if !hex(key) || !hex(hash) {
                continue;
            }
            let meta = fs::symlink_metadata(entry.path()).ok()?;
            if !meta.is_file() {
                continue;
            }
            if key == self.key {
                fs::remove_file(entry.path()).ok()?;
                continue;
            }
            files.push((meta.modified().ok()?, meta.len(), entry.path()));
        }
        files.sort_unstable_by_key(|e| std::cmp::Reverse(e.0));
        let mut used = self.len;
        for (i, (_, len, path)) in files.into_iter().enumerate() {
            if i >= MAX_FILES - 1 || len > LIMIT - used {
                fs::remove_file(path).ok()?;
            } else {
                used += len
            }
        }
        let path = self.dir.join(format!("{}-{token}.xrgb", self.key));
        // The directory lock serializes publishers. A single staging name
        // also bounds the debris left after a crash. A lost cache write
        // needs no recovery beyond a normal decode on the next miss.
        let temp = self.dir.join(".frame.tmp");
        let _ = fs::remove_file(&temp);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .ok()?;
        let result = file.write_all(data).and_then(|_| fs::rename(&temp, &path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result.ok()
    }
}

fn hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_sources_and_validate_and_bound_frames() {
        assert!(!eligible("/home/me/ColdWarm.jpg"));
        assert!(!eligible("/usr/share/backgrounds/uflinux/../private.jpg"));
        let dir = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        fs::create_dir(&dir).unwrap();
        let data = b"abcd";
        let hash = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, data).unwrap();
        let mut cache = Cache {
            dir: dir.clone(),
            key: String::new(),
            len: 4,
            _lock: File::open(&dir).unwrap(),
        };
        for i in 0..10 {
            cache.key = format!("{i:064x}");
            assert!(cache.store(&hash, data).is_some());
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), MAX_FILES);
        let mut bytes = Vec::new();
        cache.copy_pixels(&mut bytes).unwrap();
        assert_eq!(bytes, data);
        assert!(cache.copy_pixels(&mut [0u8; 2][..]).is_none());
        fs::write(dir.join(format!("{}-{hash}.xrgb", cache.key)), b"oops").unwrap();
        assert!(cache.copy_pixels(std::io::sink()).is_none());
        for malformed in [b"abc".as_slice(), b"abcde"] {
            fs::write(dir.join(format!("{}-{hash}.xrgb", cache.key)), malformed).unwrap();
            assert!(cache.copy_pixels(std::io::sink()).is_none());
        }
        assert!(cache.store(&hash, b"bad").is_none());
        let oversized = dir.join(format!("{}-{}.xrgb", "f".repeat(64), "e".repeat(64)));
        File::create(&oversized).unwrap().set_len(LIMIT).unwrap();
        fs::write(dir.join(".frame.tmp"), b"interrupted").unwrap();
        cache.store(&hash, data).unwrap();
        assert!(!oversized.exists());
        assert!(!dir.join(".frame.tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
