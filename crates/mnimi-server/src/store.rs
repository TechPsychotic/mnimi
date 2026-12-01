//! Content-addressed blob store on the data disk.
//!
//! ```text
//! <data>/objects/ab/cd/<blake3>      originals, immutable, deduplicated
//! <data>/cache/thumb/ab/<hash>-sm.jpg thumbnails (disposable)
//! <data>/tmp/                         in-flight uploads (same filesystem → atomic rename)
//! <data>/mnimi.db                     SQLite (keep on the disk, not the SD card)
//! ```

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::Context;

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn open(root: &Path) -> anyhow::Result<Self> {
        for d in ["objects", "tmp", "cache/thumb", "import"] {
            std::fs::create_dir_all(root.join(d))
                .with_context(|| format!("create {}", root.join(d).display()))?;
        }
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    /// Remove temp files left by a crash mid-upload. Only stale ones (>1 h):
    /// a CLI `import` may be staging files while the server starts, or vice versa.
    pub fn clean_stale_tmp(&self) {
        let Ok(rd) = std::fs::read_dir(self.root.join("tmp")) else {
            return;
        };
        let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for e in rd.flatten() {
            // Only loose files: tmp/uploads holds resumable parts (swept by resumable.rs).
            let md = e.metadata();
            if md.as_ref().is_ok_and(|m| m.is_file())
                && md.and_then(|m| m.modified()).is_ok_and(|t| t < cutoff)
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("mnimi.db")
    }

    /// Drop-folder for server-side imports (Takeout zips, folders) + reports.
    pub fn import_dir(&self) -> PathBuf {
        self.root.join("import")
    }

    /// Parts of resumable uploads (kept across restarts; see resumable.rs).
    pub fn uploads_dir(&self) -> PathBuf {
        self.root.join("tmp/uploads")
    }

    pub fn upload_part(&self, id: &str) -> PathBuf {
        self.uploads_dir().join(id)
    }

    /// Stable identity of this server (mDNS TXT + /api/status), so clients
    /// can tell "my home server" from another mními on the same network.
    pub fn server_id(&self) -> String {
        let p = self.root.join("server-id");
        if let Ok(s) = std::fs::read_to_string(&p) {
            let s = s.trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let _ = std::fs::write(&p, &id);
        id
    }

    pub fn tmp_path(&self) -> PathBuf {
        self.root.join("tmp").join(uuid::Uuid::new_v4().to_string())
    }

    pub fn blob_path(&self, hash: &str) -> PathBuf {
        self.root
            .join("objects")
            .join(&hash[0..2])
            .join(&hash[2..4])
            .join(hash)
    }

    pub fn thumb_path(&self, hash: &str, size: ThumbSize) -> PathBuf {
        self.root
            .join("cache/thumb")
            .join(&hash[0..2])
            .join(format!("{hash}-{}.jpg", size.suffix()))
    }

    /// Move a fully-written temp file into the store under its hash.
    /// Returns true if the blob is new, false if it was already stored.
    pub fn commit(&self, tmp: &Path, hash: &str) -> anyhow::Result<bool> {
        let dst = self.blob_path(hash);
        if dst.exists() {
            std::fs::remove_file(tmp).ok();
            return Ok(false);
        }
        std::fs::create_dir_all(dst.parent().unwrap())?;
        std::fs::rename(tmp, &dst).with_context(|| format!("commit {}", dst.display()))?;
        if let Ok(meta) = std::fs::metadata(&dst) {
            let mut p = meta.permissions();
            p.set_readonly(true);
            let _ = std::fs::set_permissions(&dst, p);
        }
        Ok(true)
    }

    /// Copy a local file into tmp while hashing it (used by `mnimi import`).
    pub fn stage_local(&self, src: &Path) -> anyhow::Result<(PathBuf, String, u64)> {
        let mut inp =
            std::fs::File::open(src).with_context(|| format!("open {}", src.display()))?;
        self.stage_reader(&mut inp)
    }

    /// Stream any reader (a file, a zip entry) into tmp while hashing it.
    pub fn stage_reader(&self, inp: &mut dyn Read) -> anyhow::Result<(PathBuf, String, u64)> {
        let tmp = self.tmp_path();
        let res = (|| -> anyhow::Result<(String, u64)> {
            let mut out = std::fs::File::create(&tmp)?;
            let mut hasher = blake3::Hasher::new();
            let mut buf = vec![0u8; 1 << 20];
            let mut size = 0u64;
            loop {
                let n = inp.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                std::io::Write::write_all(&mut out, &buf[..n])?;
                size += n as u64;
            }
            out.sync_all()?;
            Ok((hasher.finalize().to_hex().to_string(), size))
        })();
        match res {
            Ok((hash, size)) => Ok((tmp, hash, size)),
            Err(e) => {
                std::fs::remove_file(&tmp).ok();
                Err(e)
            }
        }
    }

    /// Bytes used by originals + free space on the data filesystem.
    pub fn disk_usage(&self) -> (u64, u64) {
        let total = statvfs(&self.root);
        total.unwrap_or((0, 0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbSize {
    /// Grid tile (long edge 480).
    Sm,
    /// Viewer (long edge 1920).
    Lg,
}

impl ThumbSize {
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Lg => "lg",
        }
    }
    pub fn max_edge(self) -> u32 {
        match self {
            Self::Sm => 480,
            Self::Lg => 1920,
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "sm" => Some(Self::Sm),
            "lg" => Some(Self::Lg),
            _ => None,
        }
    }
}

/// (total bytes, available bytes) of the filesystem holding `p`, via `df`
/// (avoids a libc dependency; called rarely).
fn statvfs(p: &Path) -> Option<(u64, u64)> {
    let out = std::process::Command::new("df")
        .arg("-B1")
        .arg("--output=size,avail")
        .arg(p)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().nth(1)?;
    let mut it = line.split_whitespace();
    let total = it.next()?.parse().ok()?;
    let avail = it.next()?.parse().ok()?;
    Some((total, avail))
}
