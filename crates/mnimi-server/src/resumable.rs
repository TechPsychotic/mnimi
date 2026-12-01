//! Resumable, chunked uploads — the protocol backup clients (phones on flaky
//! Wi-Fi) use instead of one-shot multipart.
//!
//! ```text
//! POST   /api/uploads            {filename,size,hash?,mtime?,…} → {id, offset} | {duplicate, asset_id}
//! PUT    /api/uploads/:id?offset=N   <raw bytes>                 → {offset}   (409 + offset if out of sync)
//! GET    /api/uploads/:id                                        → {offset, size}
//! POST   /api/uploads/:id/complete                               → {asset_id, duplicate}
//! DELETE /api/uploads/:id
//! ```
//!
//! Sessions live in SQLite and parts on the data disk (`tmp/uploads/<id>`), so
//! an upload survives a dropped connection *and* a server restart. Sending the
//! BLAKE3 `hash` up front lets the server skip files the user already has and
//! verify the bytes on completion.

use std::io::{Seek, SeekFrom, Write};

use axum::http::StatusCode;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::now;
use crate::error::ApiError;
use crate::ingest::{self, Ingested, Provenance};
use crate::store::Store;

/// Unfinished sessions older than this are swept.
pub const SESSION_TTL_SECS: i64 = 7 * 86400;
pub const MAX_CHUNK: usize = 64 << 20;

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct NewUpload {
    pub filename: String,
    pub size: u64,
    /// BLAKE3 hex of the whole file (recommended).
    pub hash: Option<String>,
    pub device_id: Option<String>,
    pub source_path: Option<String>,
    /// Unix milliseconds.
    pub mtime: Option<i64>,
    /// Client UTC offset, minutes.
    pub tz_offset: Option<i64>,
    pub folder: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Created {
    Session { id: String, offset: u64, size: u64 },
    Duplicate { duplicate: bool, asset_id: i64 },
}

pub fn create(
    c: &Connection,
    store: &Store,
    user: i64,
    req: &NewUpload,
) -> Result<Created, ApiError> {
    if req.filename.trim().is_empty() {
        return Err(ApiError::bad("filename required"));
    }
    let hash = req.hash.as_ref().map(|h| h.trim().to_ascii_lowercase());
    if let Some(h) = &hash {
        if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ApiError::bad("hash must be 64 hex chars (BLAKE3)"));
        }
        if let Some(asset_id) = c
            .query_row(
                "SELECT id FROM assets WHERE owner_id=?1 AND blob_hash=?2",
                params![user, h],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(Created::Duplicate {
                duplicate: true,
                asset_id,
            });
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    std::fs::create_dir_all(store.uploads_dir())?;
    std::fs::File::create(store.upload_part(&id))?;
    let meta = serde_json::to_string(&NewUpload {
        hash,
        ..req.clone()
    })
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let t = now();
    c.execute(
        "INSERT INTO upload_sessions(id,user_id,size,received,meta,created_at,updated_at) VALUES (?1,?2,?3,0,?4,?5,?5)",
        params![id, user, req.size as i64, meta, t],
    )?;
    Ok(Created::Session {
        id,
        offset: 0,
        size: req.size,
    })
}

fn session(c: &Connection, user: i64, id: &str) -> Result<(u64, u64, NewUpload), ApiError> {
    let (size, received, meta): (i64, i64, String) = c
        .query_row(
            "SELECT size, received, meta FROM upload_sessions WHERE id=?1 AND user_id=?2",
            params![id, user],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(ApiError::not_found)?;
    let meta: NewUpload =
        serde_json::from_str(&meta).map_err(|e| ApiError::internal(e.to_string()))?;
    Ok((size as u64, received as u64, meta))
}

pub fn status(c: &Connection, user: i64, id: &str) -> Result<(u64, u64), ApiError> {
    let (size, received, _) = session(c, user, id)?;
    Ok((received, size))
}

/// Append a chunk at `offset`. Out-of-sync offsets get 409 with the server's
/// offset in the message so the client can resume from there.
pub fn append(
    c: &Connection,
    store: &Store,
    user: i64,
    id: &str,
    offset: u64,
    bytes: &[u8],
) -> Result<u64, ApiError> {
    let (size, received, _) = session(c, user, id)?;
    if offset != received {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("offset mismatch; resume at {received}"),
        ));
    }
    if received + bytes.len() as u64 > size {
        return Err(ApiError::bad("chunk runs past the declared size"));
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(store.upload_part(id))?;
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(bytes)?;
    f.sync_data()?;
    let new = received + bytes.len() as u64;
    c.execute(
        "UPDATE upload_sessions SET received=?1, updated_at=?2 WHERE id=?3",
        params![new as i64, now(), id],
    )?;
    Ok(new)
}

pub fn complete(
    c: &mut Connection,
    store: &Store,
    user: i64,
    id: &str,
) -> Result<Ingested, ApiError> {
    let (size, received, meta) = session(c, user, id)?;
    if received != size {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("incomplete: {received} of {size} bytes"),
        ));
    }
    let part = store.upload_part(id);
    let mut f = std::fs::File::open(&part)?;
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut f, &mut hasher)?;
    let hash = hasher.finalize().to_hex().to_string();
    if let Some(expect) = &meta.hash {
        if *expect != hash {
            abort(c, store, user, id)?;
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "hash mismatch — upload discarded, start again",
            ));
        }
    }
    let prov = Provenance {
        device_id: meta.device_id.clone(),
        source_path: meta.source_path.clone(),
        mtime_ms: meta.mtime,
        tz_offset_min: meta.tz_offset,
        folder: meta.folder.clone(),
    };
    let r = ingest::ingest(c, store, user, &part, &hash, size, &meta.filename, &prov)?;
    c.execute("DELETE FROM upload_sessions WHERE id=?1", params![id])?;
    Ok(r)
}

pub fn abort(c: &Connection, store: &Store, user: i64, id: &str) -> Result<(), ApiError> {
    let n = c.execute(
        "DELETE FROM upload_sessions WHERE id=?1 AND user_id=?2",
        params![id, user],
    )?;
    if n == 0 {
        return Err(ApiError::not_found());
    }
    std::fs::remove_file(store.upload_part(id)).ok();
    Ok(())
}

/// Drop sessions untouched for `SESSION_TTL_SECS`, and part files with no session.
pub fn sweep(c: &Connection, store: &Store) -> rusqlite::Result<usize> {
    let cutoff = now() - SESSION_TTL_SECS;
    let mut s = c.prepare("SELECT id FROM upload_sessions WHERE updated_at < ?1")?;
    let stale: Vec<String> = s
        .query_map([cutoff], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in &stale {
        c.execute("DELETE FROM upload_sessions WHERE id=?1", [id])?;
        std::fs::remove_file(store.upload_part(id)).ok();
    }
    if let Ok(rd) = std::fs::read_dir(store.uploads_dir()) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let known: bool = c
                .query_row("SELECT 1 FROM upload_sessions WHERE id=?1", [&name], |_| {
                    Ok(true)
                })
                .optional()?
                .unwrap_or(false);
            if !known {
                std::fs::remove_file(e.path()).ok();
            }
        }
    }
    Ok(stale.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn setup() -> (tempfile::TempDir, Db, Store, i64) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("data")).unwrap();
        let db = Db::open(&store.db_path()).unwrap();
        let uid = db.with(|c| {
            crate::auth::create_user(c, "u", "", "secret1", false)
                .unwrap()
                .id
        });
        (dir, db, store, uid)
    }

    fn req(bytes: &[u8], hash: bool) -> NewUpload {
        NewUpload {
            filename: "notes.txt".into(),
            size: bytes.len() as u64,
            hash: hash.then(|| blake3::hash(bytes).to_hex().to_string()),
            folder: Some("/Docs".into()),
            ..Default::default()
        }
    }

    #[test]
    fn chunked_upload_resumes_and_completes() {
        let (_d, db, store, uid) = setup();
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        db.with(|c| {
            let Created::Session { id, .. } = create(c, &store, uid, &req(&data, true)).unwrap()
            else {
                panic!()
            };
            assert_eq!(append(c, &store, uid, &id, 0, &data[..4000]).unwrap(), 4000);
            // A retried/out-of-order chunk is refused with the resume point.
            let e = append(c, &store, uid, &id, 0, &data[..4000]).unwrap_err();
            assert_eq!(e.status, StatusCode::CONFLICT);
            assert!(e.msg.contains("4000"));
            // Completing early is refused.
            assert_eq!(
                complete(c, &store, uid, &id).unwrap_err().status,
                StatusCode::CONFLICT
            );
            assert_eq!(status(c, uid, &id).unwrap(), (4000, 10_000));
            assert_eq!(
                append(c, &store, uid, &id, 4000, &data[4000..]).unwrap(),
                10_000
            );
            let r = complete(c, &store, uid, &id).unwrap();
            assert!(!r.duplicate);
            let folder: String = c
                .query_row("SELECT folder FROM assets WHERE id=?1", [r.asset_id], |x| {
                    x.get(0)
                })
                .unwrap();
            assert_eq!(folder, "/Docs");
            assert!(!store.upload_part(&id).exists());
            // Same content again: the hash short-circuits, no session.
            assert_eq!(
                create(c, &store, uid, &req(&data, true)).unwrap(),
                Created::Duplicate {
                    duplicate: true,
                    asset_id: r.asset_id
                }
            );
        });
    }

    #[test]
    fn hash_mismatch_discards() {
        let (_d, db, store, uid) = setup();
        let data = b"hello world".to_vec();
        db.with(|c| {
            let mut r = req(&data, true);
            r.hash = Some(blake3::hash(b"something else").to_hex().to_string());
            let Created::Session { id, .. } = create(c, &store, uid, &r).unwrap() else {
                panic!()
            };
            append(c, &store, uid, &id, 0, &data).unwrap();
            assert_eq!(
                complete(c, &store, uid, &id).unwrap_err().status,
                StatusCode::UNPROCESSABLE_ENTITY
            );
            assert_eq!(
                status(c, uid, &id).unwrap_err().status,
                StatusCode::NOT_FOUND
            );
        });
    }

    #[test]
    fn sessions_are_private_and_bounded() {
        let (_d, db, store, uid) = setup();
        let other = db.with(|c| {
            crate::auth::create_user(c, "v", "", "secret1", false)
                .unwrap()
                .id
        });
        db.with(|c| {
            let Created::Session { id, .. } = create(c, &store, uid, &req(b"abc", false)).unwrap()
            else {
                panic!()
            };
            assert_eq!(
                append(c, &store, other, &id, 0, b"abc").unwrap_err().status,
                StatusCode::NOT_FOUND
            );
            assert_eq!(
                append(c, &store, uid, &id, 0, b"abcd").unwrap_err().status,
                StatusCode::BAD_REQUEST
            );
        });
    }
}
