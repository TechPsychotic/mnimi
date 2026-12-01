//! Users, passwords (argon2id) and opaque session tokens.
//! Token travels as `Authorization: Bearer …` (apps) or the `mnimi_session`
//! HttpOnly cookie (browser, so `<img src>` works).

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::api::AppState;
use crate::db::now;
use crate::error::ApiError;

pub const COOKIE: &str = "mnimi_session";
pub const SESSION_DAYS: i64 = 90;

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
}

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hash: {e}"))
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

pub fn validate_new(username: &str, password: &str) -> Result<(), ApiError> {
    let ok = !username.is_empty()
        && username.len() <= 32
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
    if !ok {
        return Err(ApiError::bad("username: 1–32 chars, letters/digits/._-"));
    }
    if password.len() < 6 {
        return Err(ApiError::bad("password must be at least 6 characters"));
    }
    Ok(())
}

pub fn create_user(
    conn: &Connection,
    username: &str,
    display: &str,
    password: &str,
    admin: bool,
) -> Result<User, ApiError> {
    validate_new(username, password)?;
    let display = if display.trim().is_empty() {
        username
    } else {
        display.trim()
    };
    let h = hash_password(password)?;
    conn.execute(
        "INSERT INTO users(username,display_name,pw_hash,is_admin,created_at) VALUES (?1,?2,?3,?4,?5)",
        params![username, display, h, admin, now()],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
            ApiError::bad("that username is taken")
        }
        e => e.into(),
    })?;
    Ok(User {
        id: conn.last_insert_rowid(),
        username: username.into(),
        display_name: display.into(),
        is_admin: admin,
    })
}

pub fn new_session(conn: &Connection, user_id: i64, ua: Option<&str>) -> Result<String, ApiError> {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    let token = hex::encode(b);
    let t = now();
    conn.execute(
        "INSERT INTO sessions(token,user_id,created_at,expires_at,user_agent) VALUES (?1,?2,?3,?4,?5)",
        params![token, user_id, t, t + SESSION_DAYS * 86400, ua],
    )?;
    Ok(token)
}

pub fn user_for_token(conn: &Connection, token: &str) -> Result<Option<User>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT u.id,u.username,u.display_name,u.is_admin FROM sessions s JOIN users u ON u.id=s.user_id
             WHERE s.token=?1 AND s.expires_at>?2",
            params![token, now()],
            |r| Ok(User { id: r.get(0)?, username: r.get(1)?, display_name: r.get(2)?, is_admin: r.get(3)? }),
        )
        .optional()?)
}

pub fn token_from_parts(parts: &Parts) -> Option<String> {
    if let Some(v) = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(t) = v.strip_prefix("Bearer ") {
            return Some(t.trim().to_string());
        }
    }
    let cookies = parts.headers.get_all(axum::http::header::COOKIE);
    for c in cookies.iter().filter_map(|v| v.to_str().ok()) {
        for kv in c.split(';') {
            if let Some((k, v)) = kv.trim().split_once('=') {
                if k == COOKIE {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Extractor: the signed-in user, or 401.
pub struct Auth(pub User);

#[axum::async_trait]
impl FromRequestParts<AppState> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = token_from_parts(parts).ok_or_else(ApiError::unauthorized)?;
        let user = state.db.call(move |c| user_for_token(c, &token)).await?;
        user.map(Auth).ok_or_else(ApiError::unauthorized)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn password_roundtrip() {
        let h = super::hash_password("hunter22").unwrap();
        assert!(super::verify_password("hunter22", &h));
        assert!(!super::verify_password("hunter23", &h));
    }
}
