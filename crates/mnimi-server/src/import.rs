//! `mnimi import <dir>` — ingest a local folder (an old phone dump, an external
//! disk, an unzipped Google Takeout without sidecar handling yet).

use std::path::Path;

use anyhow::{bail, Context};
use rusqlite::{params, OptionalExtension};
use walkdir::WalkDir;

use crate::db::{now, Db};
use crate::ingest::{self, Provenance};
use crate::media;
use crate::store::Store;

pub struct Opts<'a> {
    pub dir: &'a Path,
    pub username: &'a str,
    pub device: Option<&'a str>,
    /// Put documents (non-media) under this Files folder; media go to Photos.
    pub folder: Option<&'a str>,
    /// Also list media in Files (mirrors the folder tree).
    pub media_in_files: bool,
}

pub fn run(db: &Db, store: &Store, o: Opts) -> anyhow::Result<()> {
    let dir = o
        .dir
        .canonicalize()
        .with_context(|| format!("{}", o.dir.display()))?;
    let root_name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Import".into());
    let base_folder = o
        .folder
        .map(str::to_string)
        .unwrap_or_else(|| format!("/Imported/{root_name}"));
    let (uid, device_id) = db.with(|c| -> anyhow::Result<_> {
        let uid: i64 = c
            .query_row("SELECT id FROM users WHERE username=?1", params![o.username], |r| r.get(0))
            .optional()?
            .with_context(|| format!("no user '{}' (create one first: mnimi user add)", o.username))?;
        let dname = o.device.map(str::to_string).unwrap_or_else(|| format!("import: {root_name}"));
        let existing: Option<String> = c
            .query_row("SELECT id FROM devices WHERE user_id=?1 AND name=?2", params![uid, dname], |r| r.get(0))
            .optional()?;
        let id = match existing {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                c.execute(
                    "INSERT INTO devices(id,user_id,name,platform,created_at) VALUES (?1,?2,?3,'import',?4)",
                    params![id, uid, dname, now()],
                )?;
                id
            }
        };
        Ok((uid, id))
    })?;

    let (mut new, mut dup, mut failed) = (0u64, 0u64, 0u64);
    let tz = chrono::Local::now().offset().local_minus_utc() as i64 / 60;
    for entry in WalkDir::new(&dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || name.ends_with(".json") && name.contains(".supplemental")
            || name == "Thumbs.db"
        {
            continue;
        }
        let rel_dir = path
            .parent()
            .and_then(|p| p.strip_prefix(&dir).ok())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let is_media = media::media_of(&media::guess_mime(&name)) != "file";
        let folder = (!is_media || o.media_in_files).then(|| format!("{base_folder}/{rel_dir}"));
        let mtime_ms = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        let prov = Provenance {
            device_id: Some(device_id.clone()),
            source_path: Some(path.parent().unwrap_or(&dir).to_string_lossy().to_string()),
            mtime_ms,
            tz_offset_min: Some(tz),
            folder,
        };
        let res = (|| -> anyhow::Result<bool> {
            let (tmp, hash, size) = store.stage_local(path)?;
            let r = db.with(|c| ingest::ingest(c, store, uid, &tmp, &hash, size, &name, &prov));
            if r.is_err() {
                std::fs::remove_file(&tmp).ok();
            }
            Ok(r?.duplicate)
        })();
        match res {
            Ok(false) => new += 1,
            Ok(true) => dup += 1,
            Err(e) => {
                failed += 1;
                eprintln!("  ! {}: {e:#}", path.display());
            }
        }
        let total = new + dup + failed;
        if total.is_multiple_of(50) {
            eprintln!("  … {total} files ({new} new, {dup} already stored)");
        }
    }
    eprintln!("import done: {new} new, {dup} already stored, {failed} failed");
    if failed > 0 && new == 0 && dup == 0 {
        bail!("nothing imported");
    }
    Ok(())
}
