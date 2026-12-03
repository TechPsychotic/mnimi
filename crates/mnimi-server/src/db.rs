//! SQLite schema + a tiny async wrapper.
//!
//! One connection behind a mutex, used from `spawn_blocking`. That is plenty for
//! a household on a Pi 4; WAL keeps readers from blocking the writer on disk.
//!
//! Time convention: `taken_at` is the photo's *wall-clock* time encoded as if it
//! were UTC (EXIF DateTimeOriginal has no zone), so grouping by day matches what
//! the camera showed. Other `*_at` columns are real UTC unix seconds.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use rusqlite::Connection;

use crate::error::ApiError;

const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS users (
  id           INTEGER PRIMARY KEY,
  username     TEXT NOT NULL UNIQUE COLLATE NOCASE,
  display_name TEXT NOT NULL,
  pw_hash      TEXT NOT NULL,
  is_admin     INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
  token       TEXT PRIMARY KEY,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at  INTEGER NOT NULL,
  expires_at  INTEGER NOT NULL,
  user_agent  TEXT
);

-- A phone / laptop / importer that sends files. Provenance for every asset.
CREATE TABLE IF NOT EXISTS devices (
  id         TEXT PRIMARY KEY,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  platform   TEXT NOT NULL DEFAULT 'unknown',
  created_at INTEGER NOT NULL,
  last_seen  INTEGER
);

-- Physical, content-addressed bytes (BLAKE3). Shared across users; immutable.
CREATE TABLE IF NOT EXISTS blobs (
  hash       TEXT PRIMARY KEY,
  size       INTEGER NOT NULL,
  mime       TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

-- A user's view of a blob: a photo, video or document. Albums, people, places,
-- kinds, devices are all *queries* over this table ("soft links").
CREATE TABLE IF NOT EXISTS assets (
  id           INTEGER PRIMARY KEY,
  owner_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  blob_hash    TEXT NOT NULL REFERENCES blobs(hash),
  media        TEXT NOT NULL,             -- photo | video | file
  mime         TEXT NOT NULL,
  size         INTEGER NOT NULL,
  filename     TEXT NOT NULL,
  folder       TEXT,                      -- Drive-style virtual folder, NULL = photos-only
  source_path  TEXT,                      -- original path on the device
  source_kind  TEXT NOT NULL,             -- camera | screenshot | download | messaging | scan | edited | other
  device_id    TEXT REFERENCES devices(id) ON DELETE SET NULL,
  mtime        INTEGER,                   -- original modification time (UTC)
  taken_at     INTEGER NOT NULL,          -- wall clock as UTC (see header)
  taken_src    TEXT NOT NULL,             -- exif | video | filename | mtime | upload
  uploaded_at  INTEGER NOT NULL,
  width        INTEGER,
  height       INTEGER,
  orientation  INTEGER,
  duration     REAL,
  camera_make  TEXT,
  camera_model TEXT,
  lat          REAL,
  lon          REAL,
  favorite     INTEGER NOT NULL DEFAULT 0,
  views        INTEGER NOT NULL DEFAULT 0,
  trashed_at   INTEGER,
  UNIQUE(owner_id, blob_hash)
);
CREATE INDEX IF NOT EXISTS assets_timeline ON assets(owner_id, media, taken_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS assets_folder   ON assets(owner_id, folder);
CREATE INDEX IF NOT EXISTS assets_blob     ON assets(blob_hash);

CREATE VIRTUAL TABLE IF NOT EXISTS assets_fts USING fts5(
  filename, source_path, camera, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2'
);

-- Empty folders created in Files (folders with files exist implicitly).
CREATE TABLE IF NOT EXISTS folders (
  owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  path     TEXT NOT NULL,
  PRIMARY KEY (owner_id, path)
);

CREATE TABLE IF NOT EXISTS albums (
  id          INTEGER PRIMARY KEY,
  owner_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  title       TEXT NOT NULL,
  description TEXT,
  shared      INTEGER NOT NULL DEFAULT 0,   -- 1 = visible to every user in the house
  cover_asset INTEGER REFERENCES assets(id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL
);

-- Targeted sharing with specific users (in addition to `shared`).
CREATE TABLE IF NOT EXISTS album_members (
  album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  role     TEXT NOT NULL DEFAULT 'viewer', -- viewer | contributor
  PRIMARY KEY (album_id, user_id)
);

CREATE TABLE IF NOT EXISTS album_assets (
  album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  added_by INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  added_at INTEGER NOT NULL,
  PRIMARY KEY (album_id, asset_id)
);

-- Background work: thumbnails now; faces / clip / ocr later (a remote worker
-- can claim jobs through the API).
CREATE TABLE IF NOT EXISTS jobs (
  id         INTEGER PRIMARY KEY,
  kind       TEXT NOT NULL,
  asset_id   INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  state      TEXT NOT NULL DEFAULT 'pending', -- pending | running | done | failed
  attempts   INTEGER NOT NULL DEFAULT 0,
  error      TEXT,
  created_at INTEGER NOT NULL,
  UNIQUE(kind, asset_id)
);
CREATE INDEX IF NOT EXISTS jobs_pending ON jobs(state, kind);
"#;

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        Ok(Self(Arc::new(Mutex::new(conn))))
    }

    /// Run blocking DB work off the async runtime.
    pub async fn call<R, F>(&self, f: F) -> Result<R, ApiError>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<R, ApiError> + Send + 'static,
    {
        let db = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = db.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut conn)
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
    }

    /// Synchronous access, for the CLI.
    pub fn with<R>(&self, f: impl FnOnce(&mut Connection) -> R) -> R {
        let mut conn = self.0.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut conn)
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Schema version this binary expects (`PRAGMA user_version`).
pub const SCHEMA_VERSION: i64 = 4;

/// Forward-only migrations. `SCHEMA` above is the v1 baseline (all
/// `IF NOT EXISTS`); each step here moves the database one version on.
fn migrate(conn: &Connection) -> anyhow::Result<()> {
    let mut v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v < 2 {
        // v2: captions + people names (Google Takeout, later face naming) and a
        // full-text index that covers them.
        conn.execute_batch(
            r#"
            BEGIN;
            ALTER TABLE assets ADD COLUMN description TEXT;
            CREATE TABLE IF NOT EXISTS asset_people (
              asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
              name     TEXT NOT NULL,
              source   TEXT NOT NULL DEFAULT 'takeout',
              PRIMARY KEY (asset_id, name)
            );
            DROP TABLE IF EXISTS assets_fts;
            CREATE VIRTUAL TABLE assets_fts USING fts5(
              filename, source_path, camera, text,
              content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2'
            );
            INSERT INTO assets_fts(rowid, filename, source_path, camera, text)
              SELECT id, filename, COALESCE(source_path, ''),
                     TRIM(COALESCE(camera_make, '') || ' ' || COALESCE(camera_model, '')), ''
              FROM assets;
            PRAGMA user_version = 2;
            COMMIT;
            "#,
        )?;
        v = 2;
    }
    if v < 3 {
        // v3: resumable upload sessions (resumable.rs).
        conn.execute_batch(
            r#"
            BEGIN;
            CREATE TABLE IF NOT EXISTS upload_sessions (
              id         TEXT PRIMARY KEY,
              user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              size       INTEGER NOT NULL,
              received   INTEGER NOT NULL DEFAULT 0,
              meta       TEXT NOT NULL,
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );
            PRAGMA user_version = 3;
            COMMIT;
            "#,
        )?;
        v = 3;
    }
    if v < 4 {
        // v4: Takeout memory across runs, so a big export can be imported a
        // few zips at a time (and the zips deleted) in any order. A photo's
        // JSON sidecar or its album's metadata.json may come in a later batch.
        conn.execute_batch(
            r#"
            BEGIN;
            CREATE TABLE IF NOT EXISTS takeout_sidecars (
              user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              folder    TEXT NOT NULL,
              json_name TEXT NOT NULL,
              trashed   INTEGER NOT NULL DEFAULT 0,
              matched   INTEGER NOT NULL DEFAULT 0,
              data      TEXT NOT NULL,
              PRIMARY KEY (user_id, folder, json_name)
            );
            -- media imported before its sidecar was seen
            CREATE TABLE IF NOT EXISTS takeout_pending (
              user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              folder   TEXT NOT NULL,
              name     TEXT NOT NULL,
              asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
              PRIMARY KEY (user_id, folder, name)
            );
            CREATE TABLE IF NOT EXISTS takeout_albums (
              user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              folder      TEXT NOT NULL,
              album_id    INTEGER REFERENCES albums(id) ON DELETE SET NULL,
              title       TEXT,
              description TEXT,
              PRIMARY KEY (user_id, folder)
            );
            PRAGMA user_version = 4;
            COMMIT;
            "#,
        )?;
        v = 4;
    }
    debug_assert_eq!(v, SCHEMA_VERSION);
    Ok(())
}

/// (Re)write one asset's full-text row from its current columns.
pub fn reindex_fts(conn: &Connection, asset_id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM assets_fts WHERE rowid = ?1", [asset_id])?;
    conn.execute(
        "INSERT INTO assets_fts(rowid, filename, source_path, camera, text)
         SELECT a.id, a.filename, COALESCE(a.source_path, ''),
                TRIM(COALESCE(a.camera_make, '') || ' ' || COALESCE(a.camera_model, '')),
                TRIM(COALESCE(a.description, '') || ' ' ||
                     COALESCE((SELECT group_concat(name, ' ') FROM asset_people p WHERE p.asset_id = a.id), ''))
         FROM assets a WHERE a.id = ?1",
        [asset_id],
    )?;
    Ok(())
}
