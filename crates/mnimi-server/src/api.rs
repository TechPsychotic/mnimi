//! HTTP API (`/api/*`) + static web UI.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::{self, Auth, User};
use crate::db::{now, Db};
use crate::error::{ApiError, ApiResult};
use crate::ingest::{self, normalize_folder, Provenance};
use crate::media;
use crate::store::{Store, ThumbSize};

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub store: Store,
    pub jobs: Arc<Notify>,
    /// The running/last server-side import, per user id.
    pub imports: Arc<std::sync::Mutex<std::collections::HashMap<i64, ImportState>>>,
}

#[derive(Clone, Serialize, Default)]
pub struct ImportState {
    pub running: bool,
    pub inputs: Vec<String>,
    pub report: Option<crate::takeout::Report>,
    pub error: Option<String>,
}

/// Where the web UI comes from.
pub enum Web {
    /// A built `web/dist` on disk (`--web`, dev).
    Dir(PathBuf),
    /// Baked into the binary (`--features embed-web`).
    #[cfg(feature = "embed-web")]
    Embedded,
    None,
}

pub fn router(state: AppState, web: Web) -> Router {
    let api = Router::new()
        .route("/status", get(status))
        .route("/setup", post(setup))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/me", get(me))
        .route("/users", get(list_users).post(create_user))
        .route("/devices", get(list_devices).post(register_device))
        .route("/upload", post(upload).layer(DefaultBodyLimit::disable()))
        .route("/assets/check", post(check_hashes))
        .route("/uploads", post(upload_create))
        .route(
            "/uploads/:id",
            get(upload_status)
                .put(upload_chunk)
                .delete(upload_abort)
                .layer(DefaultBodyLimit::max(crate::resumable::MAX_CHUNK)),
        )
        .route("/uploads/:id/complete", post(upload_complete))
        .route("/timeline", get(timeline))
        .route("/facets", get(facets))
        .route("/stats", get(stats))
        .route(
            "/assets/:id",
            get(get_asset).patch(patch_asset).delete(trash_asset),
        )
        .route("/assets/:id/restore", post(restore_asset))
        .route("/assets/:id/view", post(view_asset))
        .route("/assets/:id/thumb", get(thumb))
        .route("/assets/:id/original", get(original))
        .route("/trash", get(trash_list))
        .route("/imports", get(imports_list))
        .route("/imports/takeout", post(import_takeout))
        .route("/files", get(files))
        .route("/folders", post(create_folder))
        .route("/albums", get(list_albums).post(create_album))
        .route(
            "/albums/:id",
            get(get_album).patch(patch_album).delete(delete_album),
        )
        .route("/albums/:id/assets", post(album_add).delete(album_remove))
        .fallback(|| async { ApiError::not_found() });

    let mut app = Router::new().nest("/api", api).with_state(state);
    match web {
        Web::Dir(dir) => {
            let index = dir.join("index.html");
            app = app.fallback_service(ServeDir::new(&dir).fallback(ServeFile::new(index)));
        }
        #[cfg(feature = "embed-web")]
        Web::Embedded => app = app.fallback(embedded::serve),
        Web::None => {}
    }
    app.layer(tower_http::trace::TraceLayer::new_for_http())
}

// ───────────────────────────── auth / users ─────────────────────────────

async fn status(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let mut parts = Request::new(()).into_parts().0;
    parts.headers = headers;
    let token = auth::token_from_parts(&parts);
    let (users, me) = st
        .db
        .call(move |c| {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
            let me = match token {
                Some(t) => auth::user_for_token(c, &t)?,
                None => None,
            };
            Ok((n, me))
        })
        .await?;
    Ok(Json(json!({
        "name": "mními",
        "version": env!("CARGO_PKG_VERSION"),
        "needs_setup": users == 0,
        "server_id": st.store.server_id(),
        "user": me,
    })))
}

#[derive(Deserialize)]
struct NewUser {
    username: String,
    password: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    is_admin: bool,
}

async fn setup(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<NewUser>,
) -> ApiResult<Response> {
    let ua = user_agent(&headers);
    let (user, token) = st
        .db
        .call(move |c| {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
            if n > 0 {
                return Err(ApiError::forbidden());
            }
            let u = auth::create_user(c, &b.username, &b.display_name, &b.password, true)?;
            let t = auth::new_session(c, u.id, ua.as_deref())?;
            Ok((u, t))
        })
        .await?;
    Ok(session_response(user, token))
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

async fn login(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Login>,
) -> ApiResult<Response> {
    let ua = user_agent(&headers);
    let res = st
        .db
        .call(move |c| {
            let row = c
                .query_row(
                    "SELECT id,username,display_name,is_admin,pw_hash FROM users WHERE username=?1",
                    params![b.username.trim()],
                    |r| {
                        Ok((
                            User {
                                id: r.get(0)?,
                                username: r.get(1)?,
                                display_name: r.get(2)?,
                                is_admin: r.get(3)?,
                            },
                            r.get::<_, String>(4)?,
                        ))
                    },
                )
                .optional()?;
            match row {
                Some((u, h)) if auth::verify_password(&b.password, &h) => {
                    let t = auth::new_session(c, u.id, ua.as_deref())?;
                    Ok(Some((u, t)))
                }
                _ => Ok(None),
            }
        })
        .await?;
    match res {
        Some((u, t)) => Ok(session_response(u, t)),
        None => {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "wrong username or password",
            ))
        }
    }
}

fn session_response(user: User, token: String) -> Response {
    let cookie = format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
        auth::COOKIE,
        auth::SESSION_DAYS * 86400
    );
    let mut r = Json(json!({ "token": token, "user": user })).into_response();
    r.headers_mut()
        .insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    r
}

async fn logout(State(st): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let mut parts = Request::new(()).into_parts().0;
    parts.headers = headers;
    if let Some(t) = auth::token_from_parts(&parts) {
        st.db
            .call(move |c| Ok(c.execute("DELETE FROM sessions WHERE token=?1", params![t])?))
            .await?;
    }
    let mut r = Json(json!({ "ok": true })).into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0",
            auth::COOKIE
        ))
        .unwrap(),
    );
    Ok(r)
}

async fn me(Auth(u): Auth) -> Json<User> {
    Json(u)
}

async fn list_users(State(st): State<AppState>, Auth(_): Auth) -> ApiResult<Json<Vec<User>>> {
    let v = st
        .db
        .call(|c| {
            let mut s =
                c.prepare("SELECT id,username,display_name,is_admin FROM users ORDER BY id")?;
            let v = s
                .query_map([], |r| {
                    Ok(User {
                        id: r.get(0)?,
                        username: r.get(1)?,
                        display_name: r.get(2)?,
                        is_admin: r.get(3)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(v))
}

async fn create_user(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<NewUser>,
) -> ApiResult<Json<User>> {
    if !u.is_admin {
        return Err(ApiError::forbidden());
    }
    let user = st
        .db
        .call(move |c| auth::create_user(c, &b.username, &b.display_name, &b.password, b.is_admin))
        .await?;
    Ok(Json(user))
}

fn user_agent(h: &HeaderMap) -> Option<String> {
    h.get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(200).collect())
}

// ───────────────────────────── devices ─────────────────────────────

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    platform: String,
    created_at: i64,
    last_seen: Option<i64>,
    assets: i64,
}

async fn list_devices(State(st): State<AppState>, Auth(u): Auth) -> ApiResult<Json<Vec<Device>>> {
    let v = st
        .db
        .call(move |c| {
            let mut s = c.prepare(
                "SELECT d.id,d.name,d.platform,d.created_at,d.last_seen,(SELECT COUNT(*) FROM assets a WHERE a.device_id=d.id)
                 FROM devices d WHERE d.user_id=?1 ORDER BY d.last_seen DESC NULLS LAST",
            )?;
            let v = s
                .query_map(params![u.id], |r| {
                    Ok(Device {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        platform: r.get(2)?,
                        created_at: r.get(3)?,
                        last_seen: r.get(4)?,
                        assets: r.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewDevice {
    name: String,
    #[serde(default)]
    platform: String,
    /// Re-register an existing id (idempotent for clients that persist it).
    id: Option<String>,
}

async fn register_device(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<NewDevice>,
) -> ApiResult<Json<serde_json::Value>> {
    let id = st
        .db
        .call(move |c| {
            let name: String = b.name.trim().chars().take(64).collect();
            if name.is_empty() {
                return Err(ApiError::bad("device name required"));
            }
            let platform = if b.platform.is_empty() { "unknown".to_string() } else { b.platform.chars().take(32).collect() };
            if let Some(id) = &b.id {
                let n = c.execute(
                    "UPDATE devices SET name=?1, platform=?2, last_seen=?3 WHERE id=?4 AND user_id=?5",
                    params![name, platform, now(), id, u.id],
                )?;
                if n == 1 {
                    return Ok(id.clone());
                }
            }
            let id = uuid::Uuid::new_v4().to_string();
            c.execute(
                "INSERT INTO devices(id,user_id,name,platform,created_at,last_seen) VALUES (?1,?2,?3,?4,?5,?5)",
                params![id, u.id, name, platform, now()],
            )?;
            Ok(id)
        })
        .await?;
    Ok(Json(json!({ "id": id })))
}

// ───────────────────────────── upload ─────────────────────────────

#[derive(Serialize)]
struct UploadResult {
    filename: String,
    asset_id: Option<i64>,
    duplicate: bool,
    error: Option<String>,
}

/// Multipart upload. Text fields apply to every `file` part that follows them
/// (`device_id`, `source_path`, `mtime` [ms], `tz_offset` [min], `folder`), so a
/// client can send `mtime,file,mtime,file,…`.
async fn upload(
    State(st): State<AppState>,
    Auth(u): Auth,
    mut mp: Multipart,
) -> ApiResult<Json<Vec<UploadResult>>> {
    let mut prov = Provenance::default();
    let mut out = Vec::new();
    while let Some(mut field) = mp
        .next_field()
        .await
        .map_err(|e| ApiError::bad(e.to_string()))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name != "file" {
            let text = field
                .text()
                .await
                .map_err(|e| ApiError::bad(e.to_string()))?;
            let text = text.trim().to_string();
            let opt = (!text.is_empty()).then(|| text.clone());
            match name.as_str() {
                "device_id" => prov.device_id = opt,
                "source_path" => prov.source_path = opt,
                "folder" => prov.folder = opt,
                "mtime" => prov.mtime_ms = text.parse().ok(),
                "tz_offset" => prov.tz_offset_min = text.parse().ok(),
                _ => {}
            }
            continue;
        }
        let filename = field.file_name().unwrap_or("untitled").to_string();
        let tmp = st.store.tmp_path();
        let mut f = tokio::fs::File::create(&tmp).await?;
        let mut hasher = blake3::Hasher::new();
        let mut size = 0u64;
        let read: Result<(), ApiError> = async {
            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|e| ApiError::bad(e.to_string()))?
            {
                hasher.update(&chunk);
                f.write_all(&chunk).await?;
                size += chunk.len() as u64;
            }
            f.sync_all().await?;
            Ok(())
        }
        .await;
        drop(f);
        if let Err(e) = read {
            tokio::fs::remove_file(&tmp).await.ok();
            return Err(e);
        }
        let hash = hasher.finalize().to_hex().to_string();
        let (store, p, fname, uid, tmp2) = (
            st.store.clone(),
            prov.clone(),
            filename.clone(),
            u.id,
            tmp.clone(),
        );
        let res = st
            .db
            .call(move |c| {
                ingest::ingest(c, &store, uid, &tmp2, &hash, size, &fname, &p)
                    .map_err(ApiError::from)
            })
            .await;
        match res {
            Ok(r) => out.push(UploadResult {
                filename,
                asset_id: Some(r.asset_id),
                duplicate: r.duplicate,
                error: None,
            }),
            Err(e) => {
                tokio::fs::remove_file(&tmp).await.ok();
                out.push(UploadResult {
                    filename,
                    asset_id: None,
                    duplicate: false,
                    error: Some(e.msg),
                });
            }
        }
    }
    st.jobs.notify_one();
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CheckReq {
    hashes: Vec<String>,
}

/// Which of these BLAKE3 hashes does the caller already have? Lets backup
/// clients skip re-sending. Only answers for the caller's own library (no
/// cross-user existence leak).
async fn check_hashes(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<CheckReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let have = st
        .db
        .call(move |c| {
            let mut s =
                c.prepare_cached("SELECT 1 FROM assets WHERE owner_id=?1 AND blob_hash=?2")?;
            let mut have = Vec::new();
            for h in b.hashes.iter().take(5000) {
                if s.exists(params![u.id, h.to_ascii_lowercase()])? {
                    have.push(h.clone());
                }
            }
            Ok(have)
        })
        .await?;
    Ok(Json(json!({ "have": have })))
}

// ───────────────────────────── assets ─────────────────────────────

#[derive(Serialize)]
pub struct Asset {
    id: i64,
    hash: String,
    media: String,
    mime: String,
    size: i64,
    filename: String,
    folder: Option<String>,
    source_path: Option<String>,
    source_kind: String,
    device: Option<String>,
    taken_at: i64,
    taken_src: String,
    uploaded_at: i64,
    width: Option<i64>,
    height: Option<i64>,
    duration: Option<f64>,
    camera_make: Option<String>,
    camera_model: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
    favorite: bool,
    views: i64,
    owner_id: i64,
    owner: String,
    trashed_at: Option<i64>,
    description: Option<String>,
}

const ASSET_COLS: &str = "a.id,a.blob_hash,a.media,a.mime,a.size,a.filename,a.folder,a.source_path,a.source_kind,d.name,
    a.taken_at,a.taken_src,a.uploaded_at,a.width,a.height,a.duration,a.camera_make,a.camera_model,a.lat,a.lon,
    a.favorite,a.views,a.owner_id,u.display_name,a.trashed_at,a.description
    FROM assets a JOIN users u ON u.id=a.owner_id LEFT JOIN devices d ON d.id=a.device_id";

fn asset_row(r: &Row) -> rusqlite::Result<Asset> {
    Ok(Asset {
        id: r.get(0)?,
        hash: r.get(1)?,
        media: r.get(2)?,
        mime: r.get(3)?,
        size: r.get(4)?,
        filename: r.get(5)?,
        folder: r.get(6)?,
        source_path: r.get(7)?,
        source_kind: r.get(8)?,
        device: r.get(9)?,
        taken_at: r.get(10)?,
        taken_src: r.get(11)?,
        uploaded_at: r.get(12)?,
        width: r.get(13)?,
        height: r.get(14)?,
        duration: r.get(15)?,
        camera_make: r.get(16)?,
        camera_model: r.get(17)?,
        lat: r.get(18)?,
        lon: r.get(19)?,
        favorite: r.get(20)?,
        views: r.get(21)?,
        owner_id: r.get(22)?,
        owner: r.get(23)?,
        trashed_at: r.get(24)?,
        description: r.get(25)?,
    })
}

/// SQL predicate: may user `?me` see asset `a`? Own it, or it sits in an album
/// they own / that is shared with the house / that they are a member of.
const VISIBLE: &str = "(a.owner_id = :me OR EXISTS (
    SELECT 1 FROM album_assets aa JOIN albums al ON al.id = aa.album_id
    WHERE aa.asset_id = a.id AND (al.owner_id = :me OR al.shared = 1
      OR EXISTS (SELECT 1 FROM album_members m WHERE m.album_id = al.id AND m.user_id = :me))))";

fn visible_asset(c: &Connection, me: i64, id: i64) -> Result<Asset, ApiError> {
    let sql = format!("SELECT {ASSET_COLS} WHERE a.id = :id AND {VISIBLE}");
    c.query_row(
        &sql,
        rusqlite::named_params! {":id": id, ":me": me},
        asset_row,
    )
    .optional()?
    .ok_or_else(ApiError::not_found)
}

fn owned_asset(c: &Connection, me: i64, id: i64) -> Result<Asset, ApiError> {
    let a = visible_asset(c, me, id)?;
    if a.owner_id != me {
        return Err(ApiError::forbidden());
    }
    Ok(a)
}

/// FTS5 query from free text: every word must prefix-match.
fn fts_query(q: &str) -> Option<String> {
    let toks: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(8)
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect();
    (!toks.is_empty()).then(|| toks.join(" "))
}

#[derive(Deserialize, Default)]
struct TimelineQ {
    /// photo | video | (all media)
    media: Option<String>,
    /// camera | screenshot | download | messaging | scan | edited | other
    source: Option<String>,
    device: Option<String>,
    year: Option<i32>,
    favorite: Option<bool>,
    q: Option<String>,
    /// `date` (default) | `size` (largest first) | `views` (most viewed first).
    sort: Option<String>,
    /// Cursor from the previous page's `next`.
    before: Option<String>,
    limit: Option<i64>,
}

/// The caller's own photos + videos, newest first, cursor-paginated.
async fn timeline(
    State(st): State<AppState>,
    Auth(u): Auth,
    Query(q): Query<TimelineQ>,
) -> ApiResult<Json<serde_json::Value>> {
    let page = st
        .db
        .call(move |c| {
            let mut sql =
                format!("SELECT {ASSET_COLS} WHERE a.owner_id = ? AND a.trashed_at IS NULL");
            let mut p: Vec<Value> = vec![u.id.into()];
            match q.media.as_deref() {
                Some(m @ ("photo" | "video")) => {
                    sql += " AND a.media = ?";
                    p.push(m.to_string().into());
                }
                _ => sql += " AND a.media IN ('photo','video')",
            }
            if let Some(s) = q.source.filter(|s| !s.is_empty()) {
                sql += " AND a.source_kind = ?";
                p.push(s.into());
            }
            if let Some(d) = q.device.filter(|s| !s.is_empty()) {
                sql += " AND a.device_id = ?";
                p.push(d.into());
            }
            if let Some(y) = q.year {
                let from = chrono::NaiveDate::from_ymd_opt(y, 1, 1)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp();
                let to = chrono::NaiveDate::from_ymd_opt(y + 1, 1, 1)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp();
                sql += " AND a.taken_at >= ? AND a.taken_at < ?";
                p.push(from.into());
                p.push(to.into());
            }
            if q.favorite == Some(true) {
                sql += " AND a.favorite = 1";
            }
            if let Some(fq) = q.q.as_deref().and_then(fts_query) {
                sql += " AND a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?)";
                p.push(fq.into());
            }
            // Keyset cursor `<sort value>:<id>` for every sort order.
            let (col, key): (&str, fn(&Asset) -> i64) = match q.sort.as_deref() {
                Some("size") => ("a.size", |a| a.size),
                Some("views") => ("a.views", |a| a.views),
                _ => ("a.taken_at", |a| a.taken_at),
            };
            if let Some((t, i)) = q.before.as_deref().and_then(|b| b.split_once(':')) {
                if let (Ok(t), Ok(i)) = (t.parse::<i64>(), i.parse::<i64>()) {
                    sql += &format!(" AND ({col}, a.id) < (?, ?)");
                    p.push(t.into());
                    p.push(i.into());
                }
            }
            let limit = q.limit.unwrap_or(300).clamp(1, 2000);
            sql += &format!(" ORDER BY {col} DESC, a.id DESC LIMIT {limit}");
            let mut s = c.prepare(&sql)?;
            let items = s
                .query_map(params_from_iter(p), asset_row)?
                .collect::<Result<Vec<_>, _>>()?;
            let next = (items.len() as i64 == limit)
                .then(|| items.last().map(|a| format!("{}:{}", key(a), a.id)))
                .flatten();
            Ok(json!({ "items": items, "next": next }))
        })
        .await?;
    Ok(Json(page))
}

async fn facets(State(st): State<AppState>, Auth(u): Auth) -> ApiResult<Json<serde_json::Value>> {
    let v = st
        .db
        .call(move |c| {
            let base = "FROM assets a WHERE a.owner_id=?1 AND a.trashed_at IS NULL AND a.media IN ('photo','video')";
            let group = |c: &Connection, expr: &str, extra: &str| -> rusqlite::Result<Vec<serde_json::Value>> {
                let sql = format!("SELECT {expr} AS k, COUNT(*) {base} {extra} GROUP BY k ORDER BY COUNT(*) DESC");
                let mut s = c.prepare(&sql)?;
                let v = s
                    .query_map(params![u.id], |r| {
                        Ok(json!({ "key": r.get::<_, Option<String>>(0)?, "count": r.get::<_, i64>(1)? }))
                    })?
                    .collect();
                v
            };
            let mut dev = c.prepare(&format!(
                "SELECT d.id, d.name, COUNT(*) {base} AND a.device_id IS NOT NULL GROUP BY a.device_id ORDER BY 3 DESC"
            ).replace("FROM assets a", "FROM assets a JOIN devices d ON d.id=a.device_id"))?;
            let devices: Vec<serde_json::Value> = dev
                .query_map(params![u.id], |r| {
                    Ok(json!({ "key": r.get::<_, String>(0)?, "label": r.get::<_, String>(1)?, "count": r.get::<_, i64>(2)? }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(json!({
                "sources": group(c, "a.source_kind", "")?,
                "media": group(c, "a.media", "")?,
                "years": group(c, "strftime('%Y', a.taken_at, 'unixepoch')", "")?,
                "cameras": group(c, "TRIM(COALESCE(a.camera_make,'') || ' ' || COALESCE(a.camera_model,''))", "AND a.camera_model IS NOT NULL")?,
                "devices": devices,
                "favorites": c.query_row(&format!("SELECT COUNT(*) {base} AND a.favorite=1"), params![u.id], |r| r.get::<_, i64>(0))?,
                "with_location": c.query_row(&format!("SELECT COUNT(*) {base} AND a.lat IS NOT NULL"), params![u.id], |r| r.get::<_, i64>(0))?,
            }))
        })
        .await?;
    Ok(Json(v))
}

async fn stats(State(st): State<AppState>, Auth(u): Auth) -> ApiResult<Json<serde_json::Value>> {
    let store = st.store.clone();
    let (disk_total, disk_free) = tokio::task::spawn_blocking(move || store.disk_usage())
        .await
        .unwrap_or((0, 0));
    let v = st
        .db
        .call(move |c| {
            let count = |m: &str| -> rusqlite::Result<(i64, i64)> {
                c.query_row(
                    "SELECT COUNT(*), COALESCE(SUM(size),0) FROM assets WHERE owner_id=?1 AND media=?2 AND trashed_at IS NULL",
                    params![u.id, m],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            };
            let (pc, pb) = count("photo")?;
            let (vc, vb) = count("video")?;
            let (fc, fb) = count("file")?;
            let (store_n, store_b): (i64, i64) =
                c.query_row("SELECT COUNT(*), COALESCE(SUM(size),0) FROM blobs", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let logical: i64 = c.query_row("SELECT COALESCE(SUM(size),0) FROM assets", [], |r| r.get(0))?;
            let pending: i64 = c.query_row("SELECT COUNT(*) FROM jobs WHERE state IN ('pending','running')", [], |r| r.get(0))?;
            let trashed: i64 =
                c.query_row("SELECT COUNT(*) FROM assets WHERE owner_id=?1 AND trashed_at IS NOT NULL", params![u.id], |r| r.get(0))?;
            Ok(json!({
                "mine": { "photos": pc, "videos": vc, "files": fc, "bytes": pb + vb + fb,
                          "photo_bytes": pb, "video_bytes": vb, "file_bytes": fb, "trashed": trashed },
                "server": { "blobs": store_n, "stored_bytes": store_b, "logical_bytes": logical,
                            "dedup_saved": (logical - store_b).max(0), "pending_jobs": pending,
                            "disk_total": disk_total, "disk_free": disk_free },
            }))
        })
        .await?;
    Ok(Json(v))
}

async fn get_asset(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    let v = st
        .db
        .call(move |c| {
            let a = visible_asset(c, u.id, id)?;
            let mut s = c.prepare(
                "SELECT al.id, al.title FROM albums al JOIN album_assets aa ON aa.album_id=al.id
                 WHERE aa.asset_id=?1 AND (al.owner_id=?2 OR al.shared=1
                   OR EXISTS (SELECT 1 FROM album_members m WHERE m.album_id=al.id AND m.user_id=?2))"
            )?;
            let albums: Vec<serde_json::Value> = s
                .query_map(params![id, u.id], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)? })))?
                .collect::<Result<_, _>>()?;
            let mut s = c.prepare("SELECT name FROM asset_people WHERE asset_id=?1 ORDER BY name")?;
            let people: Vec<String> = s.query_map(params![id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(json!({ "asset": a, "albums": albums, "people": people, "mine": a.owner_id == u.id }))
        })
        .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AssetPatch {
    favorite: Option<bool>,
    filename: Option<String>,
    /// Move in Files; empty string = remove from Files (photo-only).
    folder: Option<String>,
}

async fn patch_asset(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Json(b): Json<AssetPatch>,
) -> ApiResult<Json<Asset>> {
    let a = st
        .db
        .call(move |c| {
            owned_asset(c, u.id, id)?;
            if let Some(f) = b.favorite {
                c.execute("UPDATE assets SET favorite=?1 WHERE id=?2", params![f, id])?;
            }
            if let Some(n) = b
                .filename
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty() && !n.contains('/'))
            {
                c.execute("UPDATE assets SET filename=?1 WHERE id=?2", params![n, id])?;
            }
            if let Some(f) = b.folder {
                let f = (!f.trim().is_empty()).then(|| normalize_folder(&f));
                c.execute("UPDATE assets SET folder=?1 WHERE id=?2", params![f, id])?;
            }
            visible_asset(c, u.id, id)
        })
        .await?;
    Ok(Json(a))
}

async fn trash_asset(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    st.db
        .call(move |c| {
            owned_asset(c, u.id, id)?;
            c.execute(
                "UPDATE assets SET trashed_at=?1 WHERE id=?2",
                params![now(), id],
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn restore_asset(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    st.db
        .call(move |c| {
            owned_asset(c, u.id, id)?;
            c.execute("UPDATE assets SET trashed_at=NULL WHERE id=?1", params![id])?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn trash_list(State(st): State<AppState>, Auth(u): Auth) -> ApiResult<Json<Vec<Asset>>> {
    let v = st
        .db
        .call(move |c| {
            let mut s = c.prepare(&format!(
                "SELECT {ASSET_COLS} WHERE a.owner_id=?1 AND a.trashed_at IS NOT NULL ORDER BY a.trashed_at DESC"
            ))?;
            let v = s.query_map(params![u.id], asset_row)?.collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(v))
}

/// "Frequency" signal for ranking (and a future Memories feed).
async fn view_asset(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    st.db
        .call(move |c| {
            visible_asset(c, u.id, id)?;
            c.execute("UPDATE assets SET views=views+1 WHERE id=?1", params![id])?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ThumbQ {
    size: Option<String>,
}

async fn thumb(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Query(q): Query<ThumbQ>,
) -> ApiResult<Response> {
    let size = ThumbSize::parse(q.size.as_deref().unwrap_or("sm"))
        .ok_or_else(|| ApiError::bad("size: sm|lg"))?;
    let (hash, mime, orient) = st
        .db
        .call(move |c| {
            visible_asset(c, u.id, id)?;
            Ok(c.query_row(
                "SELECT blob_hash, mime, orientation FROM assets WHERE id=?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<u32>>(2)?,
                    ))
                },
            )?)
        })
        .await?;
    let path = st.store.thumb_path(&hash, size);
    if !path.exists() {
        if media::media_of(&mime) == "file" {
            return Err(ApiError::not_found());
        }
        let (src, dst) = (st.store.blob_path(&hash), path.clone());
        tokio::task::spawn_blocking(move || media::make_thumb(&src, &mime, orient, size, &dst))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    }
    let bytes = tokio::fs::read(&path).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
struct OrigQ {
    download: Option<bool>,
}

/// The original bytes, with Range support (video seeking).
async fn original(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Query(q): Query<OrigQ>,
    req: Request,
) -> ApiResult<Response> {
    let a = st.db.call(move |c| visible_asset(c, u.id, id)).await?;
    let path = st.store.blob_path(&a.hash);
    // ServeFile's error type is Infallible.
    let Ok(res) = ServeFile::new_with_mime(
        &path,
        &a.mime
            .parse()
            .unwrap_or(mime_guess::mime::APPLICATION_OCTET_STREAM),
    )
    .oneshot(req)
    .await;
    let mut res = res.map(Body::new);
    let disp = if q.download == Some(true) {
        "attachment"
    } else {
        "inline"
    };
    let fname: String = a
        .filename
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    let ascii: String = fname
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let enc: String = fname
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b".-_".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    if let Ok(v) = HeaderValue::from_str(&format!(
        "{disp}; filename=\"{ascii}\"; filename*=UTF-8''{enc}"
    )) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    Ok(res)
}

// ───────────────────────────── files (Drive) ─────────────────────────────

#[derive(Deserialize)]
struct FilesQ {
    folder: Option<String>,
}

async fn files(
    State(st): State<AppState>,
    Auth(u): Auth,
    Query(q): Query<FilesQ>,
) -> ApiResult<Json<serde_json::Value>> {
    let folder = normalize_folder(q.folder.as_deref().unwrap_or("/"));
    let v = st
        .db
        .call(move |c| {
            let prefix = if folder == "/" { "/".to_string() } else { format!("{folder}/") };
            let mut subs: std::collections::BTreeMap<String, i64> = Default::default();
            let mut s = c.prepare(
                "SELECT folder, COUNT(*) FROM assets WHERE owner_id=?1 AND trashed_at IS NULL AND folder IS NOT NULL
                 AND substr(folder,1,length(?2))=?2 GROUP BY folder
                 UNION ALL SELECT path, 0 FROM folders WHERE owner_id=?1 AND substr(path,1,length(?2))=?2",
            )?;
            let rows = s.query_map(params![u.id, prefix], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (f, n) = row?;
                if let Some(rest) = f.strip_prefix(&prefix) {
                    if let Some(first) = rest.split('/').next().filter(|x| !x.is_empty()) {
                        *subs.entry(first.to_string()).or_default() += n;
                    }
                }
            }
            let mut s = c.prepare(&format!(
                "SELECT {ASSET_COLS} WHERE a.owner_id=?1 AND a.trashed_at IS NULL AND a.folder=?2 ORDER BY a.filename COLLATE NOCASE"
            ))?;
            let items = s.query_map(params![u.id, folder], asset_row)?.collect::<Result<Vec<_>, _>>()?;
            let folders: Vec<_> = subs.into_iter().map(|(name, count)| json!({ "name": name, "count": count })).collect();
            Ok(json!({ "folder": folder, "folders": folders, "files": items }))
        })
        .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewFolder {
    path: String,
}

async fn create_folder(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<NewFolder>,
) -> ApiResult<Json<serde_json::Value>> {
    let path = normalize_folder(&b.path);
    if path == "/" {
        return Err(ApiError::bad("folder name required"));
    }
    let p2 = path.clone();
    st.db
        .call(move |c| {
            Ok(c.execute(
                "INSERT OR IGNORE INTO folders(owner_id,path) VALUES (?1,?2)",
                params![u.id, p2],
            )?)
        })
        .await?;
    Ok(Json(json!({ "path": path })))
}

// ───────────────────────────── albums ─────────────────────────────

const ALBUM_VISIBLE: &str = "(al.owner_id = :me OR al.shared = 1
    OR EXISTS (SELECT 1 FROM album_members m WHERE m.album_id = al.id AND m.user_id = :me))";

fn album_json(r: &Row, me: i64) -> rusqlite::Result<serde_json::Value> {
    let owner_id: i64 = r.get(3)?;
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "title": r.get::<_, String>(1)?,
        "description": r.get::<_, Option<String>>(2)?,
        "owner_id": owner_id,
        "owner": r.get::<_, String>(4)?,
        "shared": r.get::<_, bool>(5)?,
        "created_at": r.get::<_, i64>(6)?,
        "count": r.get::<_, i64>(7)?,
        "cover": r.get::<_, Option<i64>>(8)?,
        "mine": owner_id == me,
    }))
}

const ALBUM_COLS: &str = "al.id, al.title, al.description, al.owner_id, u.display_name, al.shared, al.created_at,
    (SELECT COUNT(*) FROM album_assets aa JOIN assets a ON a.id=aa.asset_id WHERE aa.album_id=al.id AND a.trashed_at IS NULL),
    COALESCE(al.cover_asset, (SELECT aa.asset_id FROM album_assets aa JOIN assets a ON a.id=aa.asset_id
        WHERE aa.album_id=al.id AND a.trashed_at IS NULL ORDER BY a.taken_at DESC LIMIT 1))
    FROM albums al JOIN users u ON u.id = al.owner_id";

async fn list_albums(
    State(st): State<AppState>,
    Auth(u): Auth,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    let v = st
        .db
        .call(move |c| {
            let mut s = c.prepare(&format!(
                "SELECT {ALBUM_COLS} WHERE {ALBUM_VISIBLE} ORDER BY al.created_at DESC"
            ))?;
            let v = s
                .query_map(rusqlite::named_params! {":me": u.id}, |r| {
                    album_json(r, u.id)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewAlbum {
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    shared: bool,
    #[serde(default)]
    asset_ids: Vec<i64>,
}

async fn create_album(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<NewAlbum>,
) -> ApiResult<Json<serde_json::Value>> {
    let v = st
        .db
        .call(move |c| {
            let title = b.title.trim();
            if title.is_empty() {
                return Err(ApiError::bad("album title required"));
            }
            c.execute(
                "INSERT INTO albums(owner_id,title,description,shared,created_at) VALUES (?1,?2,?3,?4,?5)",
                params![u.id, title, b.description, b.shared, now()],
            )?;
            let id = c.last_insert_rowid();
            add_to_album(c, u.id, id, &b.asset_ids)?;
            let mut s = c.prepare(&format!("SELECT {ALBUM_COLS} WHERE al.id = :id"))?;
            Ok(s.query_row(rusqlite::named_params! {":id": id}, |r| album_json(r, u.id))?)
        })
        .await?;
    Ok(Json(v))
}

/// Album must be visible and the caller must be allowed to add (owner, house-
/// shared album, or contributor). Only the caller's *own* assets can be added,
/// so nobody re-shares someone else's private photo.
fn add_to_album(c: &Connection, me: i64, album: i64, ids: &[i64]) -> Result<usize, ApiError> {
    let can: bool = c
        .query_row(
            "SELECT al.owner_id = ?2 OR al.shared = 1 OR EXISTS (SELECT 1 FROM album_members m
               WHERE m.album_id = al.id AND m.user_id = ?2 AND m.role = 'contributor') FROM albums al WHERE al.id = ?1",
            params![album, me],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(ApiError::not_found)?;
    if !can {
        return Err(ApiError::forbidden());
    }
    let mut s = c.prepare_cached(
        "INSERT OR IGNORE INTO album_assets(album_id,asset_id,added_by,added_at)
         SELECT ?1, id, ?2, ?3 FROM assets WHERE id = ?4 AND owner_id = ?2 AND media IN ('photo','video')",
    )?;
    let t = now();
    let mut n = 0;
    for id in ids.iter().take(10_000) {
        n += s.execute(params![album, me, t, id])?;
    }
    Ok(n)
}

async fn get_album(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    let v = st
        .db
        .call(move |c| {
            let mut s = c.prepare(&format!("SELECT {ALBUM_COLS} WHERE al.id = :id AND {ALBUM_VISIBLE}"))?;
            let album = s
                .query_row(rusqlite::named_params! {":id": id, ":me": u.id}, |r| album_json(r, u.id))
                .optional()?
                .ok_or_else(ApiError::not_found)?;
            let mut s = c.prepare(&format!(
                "SELECT {ASSET_COLS} JOIN album_assets aa ON aa.asset_id=a.id WHERE aa.album_id=?1 AND a.trashed_at IS NULL
                 ORDER BY a.taken_at DESC, a.id DESC"
            ))?;
            let items = s.query_map(params![id], asset_row)?.collect::<Result<Vec<_>, _>>()?;
            Ok(json!({ "album": album, "items": items }))
        })
        .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AlbumPatch {
    title: Option<String>,
    description: Option<String>,
    shared: Option<bool>,
    cover: Option<i64>,
}

async fn patch_album(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Json(b): Json<AlbumPatch>,
) -> ApiResult<Json<serde_json::Value>> {
    st.db
        .call(move |c| {
            album_owner_check(c, u.id, id)?;
            if let Some(t) = b.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                c.execute("UPDATE albums SET title=?1 WHERE id=?2", params![t, id])?;
            }
            if let Some(d) = b.description {
                c.execute(
                    "UPDATE albums SET description=?1 WHERE id=?2",
                    params![d, id],
                )?;
            }
            if let Some(s) = b.shared {
                c.execute("UPDATE albums SET shared=?1 WHERE id=?2", params![s, id])?;
            }
            if let Some(cv) = b.cover {
                c.execute(
                    "UPDATE albums SET cover_asset=?1 WHERE id=?2",
                    params![cv, id],
                )?;
            }
            Ok(())
        })
        .await?;
    get_album(State(st), Auth(u), Path(id)).await
}

fn album_owner_check(c: &Connection, me: i64, id: i64) -> Result<(), ApiError> {
    let owner: i64 = c.query_row(
        "SELECT owner_id FROM albums WHERE id=?1",
        params![id],
        |r| r.get(0),
    )?;
    if owner != me {
        return Err(ApiError::forbidden());
    }
    Ok(())
}

async fn delete_album(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    st.db
        .call(move |c| {
            album_owner_check(c, u.id, id)?;
            c.execute("DELETE FROM albums WHERE id=?1", params![id])?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AssetIds {
    asset_ids: Vec<i64>,
}

async fn album_add(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Json(b): Json<AssetIds>,
) -> ApiResult<Json<serde_json::Value>> {
    let n = st
        .db
        .call(move |c| add_to_album(c, u.id, id, &b.asset_ids))
        .await?;
    Ok(Json(json!({ "added": n })))
}

/// Album owner can remove anything; others only what they added.
async fn album_remove(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<i64>,
    Json(b): Json<AssetIds>,
) -> ApiResult<Json<serde_json::Value>> {
    let n = st
        .db
        .call(move |c| {
            let owner: i64 = c.query_row("SELECT owner_id FROM albums WHERE id=?1", params![id], |r| r.get(0))?;
            let mut s = c.prepare(
                "DELETE FROM album_assets WHERE album_id=?1 AND asset_id=?2 AND (?3 OR added_by=?4)",
            )?;
            let mut n = 0;
            for a in &b.asset_ids {
                n += s.execute(params![id, a, owner == u.id, u.id])?;
            }
            Ok(n)
        })
        .await?;
    Ok(Json(json!({ "removed": n })))
}

// ───────────────────────────── imports (Google Takeout) ─────────────────────────────

/// Each user's private drop folder: `<data>/import/<username>/`. Copy Takeout
/// zips or folders there (SMB, scp, USB) and start the import from the UI.
fn user_import_dir(st: &AppState, u: &User) -> std::io::Result<PathBuf> {
    let d = st.store.import_dir().join(&u.username);
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

async fn imports_list(
    State(st): State<AppState>,
    Auth(u): Auth,
) -> ApiResult<Json<serde_json::Value>> {
    let dir = user_import_dir(&st, &u)?;
    let mut items = Vec::new();
    for e in std::fs::read_dir(&dir)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let md = e.metadata()?;
        let kind = if md.is_dir() {
            "folder"
        } else if name.to_lowercase().ends_with(".zip") {
            "zip"
        } else {
            continue;
        };
        items.push(
            json!({ "name": name, "kind": kind, "size": if md.is_file() { md.len() } else { 0 } }),
        );
    }
    items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let state = st.imports.lock().unwrap().get(&u.id).cloned();
    Ok(Json(
        json!({ "folder": dir.display().to_string(), "items": items, "state": state }),
    ))
}

#[derive(Deserialize)]
struct TakeoutReq {
    names: Vec<String>,
    #[serde(default)]
    tz: Option<String>,
}

async fn import_takeout(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<TakeoutReq>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.names.is_empty() {
        return Err(ApiError::bad("choose at least one zip or folder"));
    }
    let base = user_import_dir(&st, &u)?;
    let mut inputs = Vec::new();
    for n in &b.names {
        if n.contains('/') || n.contains('\\') || n.starts_with('.') {
            return Err(ApiError::bad("invalid name"));
        }
        inputs.extend(
            crate::takeout::input_paths(&base, n).map_err(|e| ApiError::bad(format!("{e:#}")))?,
        );
    }
    let tz_offset_min = crate::takeout::parse_tz(b.tz.as_deref().unwrap_or("local"))
        .map_err(|e| ApiError::bad(e.to_string()))?;
    {
        let mut m = st.imports.lock().unwrap();
        if m.values().any(|s| s.running) {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "an import is already running",
            ));
        }
        m.insert(
            u.id,
            ImportState {
                running: true,
                inputs: b.names.clone(),
                report: None,
                error: None,
            },
        );
    }
    let (db, store, imports, uid, jobs) = (
        st.db.clone(),
        st.store.clone(),
        st.imports.clone(),
        u.id,
        st.jobs.clone(),
    );
    let opts = crate::takeout::Opts {
        inputs,
        username: u.username.clone(),
        tz_offset_min,
        reports_dir: Some(crate::takeout::default_reports_dir(&st.store)),
    };
    tokio::task::spawn_blocking(move || {
        let imports2 = imports.clone();
        let mut tick = 0u32;
        let res = crate::takeout::run(&db, &store, &opts, &mut |r| {
            if let Some(s) = imports2.lock().unwrap().get_mut(&uid) {
                s.report = Some(r.clone());
            }
            tick += 1;
            if tick.is_multiple_of(8) {
                jobs.notify_one(); // start thumbnailing while the import continues
            }
        });
        let mut m = imports.lock().unwrap();
        let s = m.entry(uid).or_default();
        s.running = false;
        match res {
            Ok(r) => s.report = Some(r),
            Err(e) => s.error = Some(format!("{e:#}")),
        }
        jobs.notify_one();
    });
    Ok(Json(json!({ "started": true })))
}

// ───────────────────────────── resumable uploads ─────────────────────────────

async fn upload_create(
    State(st): State<AppState>,
    Auth(u): Auth,
    Json(b): Json<crate::resumable::NewUpload>,
) -> ApiResult<Json<crate::resumable::Created>> {
    let store = st.store.clone();
    Ok(Json(
        st.db
            .call(move |c| crate::resumable::create(c, &store, u.id, &b))
            .await?,
    ))
}

async fn upload_status(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (offset, size) = st
        .db
        .call(move |c| crate::resumable::status(c, u.id, &id))
        .await?;
    Ok(Json(json!({ "offset": offset, "size": size })))
}

#[derive(Deserialize)]
struct OffsetQ {
    offset: u64,
}

async fn upload_chunk(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<String>,
    Query(q): Query<OffsetQ>,
    body: axum::body::Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    let store = st.store.clone();
    let offset = st
        .db
        .call(move |c| crate::resumable::append(c, &store, u.id, &id, q.offset, &body))
        .await?;
    Ok(Json(json!({ "offset": offset })))
}

async fn upload_complete(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::ingest::Ingested>> {
    let store = st.store.clone();
    let r = st
        .db
        .call(move |c| crate::resumable::complete(c, &store, u.id, &id))
        .await?;
    st.jobs.notify_one();
    Ok(Json(r))
}

async fn upload_abort(
    State(st): State<AppState>,
    Auth(u): Auth,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let store = st.store.clone();
    st.db
        .call(move |c| crate::resumable::abort(c, &store, u.id, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(feature = "embed-web")]
mod embedded {
    use axum::http::{header, StatusCode, Uri};
    use axum::response::{IntoResponse, Response};

    #[derive(rust_embed::RustEmbed)]
    #[folder = "../../web/dist"]
    struct Assets;

    pub fn available() -> bool {
        Assets::get("index.html").is_some()
    }

    /// SPA serving: real files by path, everything else → index.html.
    pub async fn serve(uri: Uri) -> Response {
        let path = uri.path().trim_start_matches('/');
        let (file, path) = match Assets::get(path).filter(|_| !path.is_empty()) {
            Some(f) => (f, path),
            None => match Assets::get("index.html") {
                Some(f) => (f, "index.html"),
                None => return StatusCode::NOT_FOUND.into_response(),
            },
        };
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        // Vite fingerprints assets/*, so they can be cached forever.
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        (
            [
                (header::CONTENT_TYPE, mime.as_ref().to_string()),
                (header::CACHE_CONTROL, cache.to_string()),
            ],
            file.data,
        )
            .into_response()
    }
}

#[cfg(feature = "embed-web")]
pub fn embedded_available() -> bool {
    embedded::available()
}
