//! The single path every byte takes into mními (web upload, phone backup,
//! folder import, later Takeout): staged temp file → CAS commit → metadata →
//! asset row → jobs.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::now;
use crate::media;
use crate::store::Store;

/// Where a file came from. Everything optional; the more the client sends, the
/// better the timeline and the "kind" facets.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct Provenance {
    pub device_id: Option<String>,
    /// Directory on the source device, e.g. `/sdcard/DCIM/Camera`.
    pub source_path: Option<String>,
    /// Original mtime, unix milliseconds UTC.
    pub mtime_ms: Option<i64>,
    /// Client's UTC offset in minutes, to turn mtime into wall-clock time.
    pub tz_offset_min: Option<i64>,
    /// Drive-style folder; `None` = photo backup (Photos only).
    pub folder: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Ingested {
    pub asset_id: i64,
    pub hash: String,
    /// The asset already existed for this user (same bytes).
    pub duplicate: bool,
}

pub fn normalize_folder(f: &str) -> String {
    let parts: Vec<&str> = f
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    format!("/{}", parts.join("/"))
}

// One call site per ingest path; a params struct would just restate the list.
#[allow(clippy::too_many_arguments)]
pub fn ingest(
    conn: &mut Connection,
    store: &Store,
    owner_id: i64,
    tmp: &Path,
    hash: &str,
    size: u64,
    filename: &str,
    prov: &Provenance,
) -> anyhow::Result<Ingested> {
    let filename = sanitize_filename(filename);
    // Same user, same bytes → no new asset (but fill in a folder if this upload
    // gave one, so "upload to Files" of an already-backed-up photo still shows).
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM assets WHERE owner_id=?1 AND blob_hash=?2",
            params![owner_id, hash],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        std::fs::remove_file(tmp).ok();
        if let Some(f) = &prov.folder {
            conn.execute(
                "UPDATE assets SET folder=COALESCE(folder, ?1), trashed_at=NULL WHERE id=?2",
                params![normalize_folder(f), id],
            )?;
        }
        return Ok(Ingested {
            asset_id: id,
            hash: hash.into(),
            duplicate: true,
        });
    }

    let mime = media::guess_mime(&filename);
    store.commit(tmp, hash)?;
    let blob = store.blob_path(hash);
    let ts = now();
    conn.execute(
        "INSERT OR IGNORE INTO blobs(hash,size,mime,created_at) VALUES (?1,?2,?3,?4)",
        params![hash, size as i64, mime, ts],
    )?;

    let media_kind = media::media_of(&mime);
    let meta = media::extract(&blob, &mime);

    // Taken-at precedence: EXIF/video tag → filename → device mtime → now.
    let wall_mtime = prov
        .mtime_ms
        .map(|ms| ms / 1000 + prov.tz_offset_min.unwrap_or(0) * 60);
    let local_off = || chrono::Local::now().offset().local_minus_utc() as i64 / 60;
    let (taken_at, taken_src) = if let (Some(t), Some(s)) = (meta.taken_at, meta.taken_src) {
        // Video `creation_time` is a UTC instant; shift it to the uploader's
        // wall clock so it groups like EXIF photos do.
        if s == "video" {
            (t + prov.tz_offset_min.unwrap_or_else(local_off) * 60, s)
        } else {
            (t, s)
        }
    } else if let Some(t) = media::date_from_filename(&filename) {
        (t, "filename")
    } else if let Some(t) = wall_mtime {
        (t, "mtime")
    } else {
        (
            ts + prov.tz_offset_min.unwrap_or_else(local_off) * 60,
            "upload",
        )
    };

    let has_camera = meta.make.is_some() || meta.model.is_some();
    let source_kind = if media_kind == "file" {
        "other"
    } else {
        media::classify_source(prov.source_path.as_deref(), &filename, has_camera)
    };
    let device_id = match &prov.device_id {
        Some(d) => conn
            .query_row(
                "SELECT id FROM devices WHERE id=?1 AND user_id=?2",
                params![d, owner_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?,
        None => None,
    };
    if let Some(d) = &device_id {
        conn.execute(
            "UPDATE devices SET last_seen=?1 WHERE id=?2",
            params![ts, d],
        )?;
    }

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO assets(owner_id,blob_hash,media,mime,size,filename,folder,source_path,source_kind,device_id,
                            mtime,taken_at,taken_src,uploaded_at,width,height,orientation,duration,
                            camera_make,camera_model,lat,lon)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        params![
            owner_id,
            hash,
            media_kind,
            mime,
            size as i64,
            filename,
            prov.folder.as_deref().map(normalize_folder),
            prov.source_path,
            source_kind,
            device_id,
            prov.mtime_ms.map(|m| m / 1000),
            taken_at,
            taken_src,
            ts,
            meta.width,
            meta.height,
            meta.orientation,
            meta.duration,
            meta.make,
            meta.model,
            meta.lat,
            meta.lon,
        ],
    )?;
    let id = tx.last_insert_rowid();
    let camera = format!(
        "{} {}",
        meta.make.as_deref().unwrap_or(""),
        meta.model.as_deref().unwrap_or("")
    );
    tx.execute(
        "INSERT INTO assets_fts(rowid, filename, source_path, camera) VALUES (?1, ?2, ?3, ?4)",
        params![
            id,
            filename,
            prov.source_path.as_deref().unwrap_or(""),
            camera.trim()
        ],
    )?;
    if media_kind != "file" {
        tx.execute(
            "INSERT OR IGNORE INTO jobs(kind,asset_id,created_at) VALUES ('thumb',?1,?2)",
            params![id, ts],
        )?;
    }
    tx.commit()?;
    Ok(Ingested {
        asset_id: id,
        hash: hash.into(),
        duplicate: false,
    })
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let s: String = base.chars().filter(|c| !c.is_control()).collect();
    if s.is_empty() || s == "." || s == ".." {
        "untitled".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders() {
        assert_eq!(normalize_folder("a/b/"), "/a/b");
        assert_eq!(normalize_folder("/../x//y"), "/x/y");
        assert_eq!(normalize_folder(""), "/");
    }

    #[test]
    fn names() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("C:\\x\\y.jpg"), "y.jpg");
        assert_eq!(sanitize_filename(".."), "untitled");
    }
}
