//! HTTP-level tests against the real router: setup, sessions, privacy,
//! sharing, files. No network — requests go straight into the service.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use crate::api::{router, AppState, Web};
use crate::db::Db;
use crate::store::Store;

struct App {
    _dir: tempfile::TempDir,
    router: Router,
}

struct Resp {
    status: StatusCode,
    json: Value,
    cookie: Option<String>,
}

fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("data")).unwrap();
    let db = Db::open(&store.db_path()).unwrap();
    let state = AppState {
        db,
        store,
        jobs: Default::default(),
        imports: Default::default(),
    };
    App {
        router: router(state, Web::None),
        _dir: dir,
    }
}

impl App {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> Resp {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        self.raw(req).await
    }

    async fn raw(&self, req: Request<Body>) -> Resp {
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(String::from);
        let bytes = to_bytes(res.into_body(), 64 << 20).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Resp {
            status,
            json,
            cookie,
        }
    }

    async fn login(&self, user: &str, pw: &str) -> String {
        let r = self
            .send(
                Method::POST,
                "/api/auth/login",
                None,
                Some(json!({"username": user, "password": pw})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.json);
        r.cookie.unwrap()
    }

    async fn upload(&self, cookie: &str, name: &str, bytes: &[u8], folder: Option<&str>) -> Value {
        let bnd = "XmnimiBOUNDARYx";
        let mut body = Vec::new();
        if let Some(f) = folder {
            body.extend(
                format!(
                    "--{bnd}\r\nContent-Disposition: form-data; name=\"folder\"\r\n\r\n{f}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend(format!("--{bnd}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend(bytes);
        body.extend(format!("\r\n--{bnd}--\r\n").as_bytes());
        let req = Request::post("/api/upload")
            .header(header::COOKIE, cookie)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={bnd}"),
            )
            .body(Body::from(body))
            .unwrap();
        let r = self.raw(req).await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.json);
        r.json[0].clone()
    }
}

fn jpeg(seed: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(32, 24, |x, y| {
        image::Rgb([seed, (x * 7) as u8, (y * 9) as u8])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&img)
        .unwrap();
    out
}

#[tokio::test]
async fn setup_login_and_auth_guard() {
    let a = app();
    assert_eq!(
        a.send(Method::GET, "/api/status", None, None).await.json["needs_setup"],
        true
    );
    let r = a
        .send(
            Method::POST,
            "/api/setup",
            None,
            Some(json!({"username": "alice", "password": "secret1"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["user"]["is_admin"], true);
    // Setup is one-shot.
    let again = a
        .send(
            Method::POST,
            "/api/setup",
            None,
            Some(json!({"username": "mallory", "password": "secret1"})),
        )
        .await;
    assert_eq!(again.status, StatusCode::FORBIDDEN);
    // Wrong password, missing session.
    let bad = a
        .send(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({"username": "alice", "password": "nope"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        a.send(Method::GET, "/api/timeline", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let c = a.login("alice", "secret1").await;
    assert_eq!(
        a.send(Method::GET, "/api/me", Some(&c), None).await.json["username"],
        "alice"
    );
    // Logout kills the session.
    a.send(Method::POST, "/api/auth/logout", Some(&c), None)
        .await;
    assert_eq!(
        a.send(Method::GET, "/api/me", Some(&c), None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn libraries_are_private_until_shared() {
    let a = app();
    a.send(
        Method::POST,
        "/api/setup",
        None,
        Some(json!({"username": "alice", "password": "secret1"})),
    )
    .await;
    let alice = a.login("alice", "secret1").await;
    // Only admins add users.
    let r = a
        .send(
            Method::POST,
            "/api/users",
            Some(&alice),
            Some(json!({"username": "bob", "password": "secret1"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let bob = a.login("bob", "secret1").await;
    let r = a
        .send(
            Method::POST,
            "/api/users",
            Some(&bob),
            Some(json!({"username": "eve", "password": "secret1"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let up = a.upload(&alice, "beach.jpg", &jpeg(1), None).await;
    let id = up["asset_id"].as_i64().unwrap();
    let tl = a
        .send(Method::GET, "/api/timeline", Some(&alice), None)
        .await;
    assert_eq!(tl.json["items"].as_array().unwrap().len(), 1);
    assert_eq!(tl.json["items"][0]["width"], 32);

    // Bob sees nothing of Alice's.
    assert_eq!(
        a.send(Method::GET, "/api/timeline", Some(&bob), None)
            .await
            .json["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    for path in [
        format!("/api/assets/{id}"),
        format!("/api/assets/{id}/thumb"),
        format!("/api/assets/{id}/original"),
    ] {
        assert_eq!(
            a.send(Method::GET, &path, Some(&bob), None).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    // …and can't touch it.
    assert_eq!(
        a.send(
            Method::DELETE,
            &format!("/api/assets/{id}"),
            Some(&bob),
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    // Bob can't put Alice's photo in his own album.
    let bob_album = a
        .send(
            Method::POST,
            "/api/albums",
            Some(&bob),
            Some(json!({"title": "mine", "asset_ids": [id]})),
        )
        .await;
    assert_eq!(bob_album.json["count"], 0);

    // Alice shares it through a house-wide album.
    let al = a
        .send(
            Method::POST,
            "/api/albums",
            Some(&alice),
            Some(json!({"title": "Goa", "shared": true, "asset_ids": [id]})),
        )
        .await;
    assert_eq!(al.json["count"], 1);
    let albums = a.send(Method::GET, "/api/albums", Some(&bob), None).await;
    assert!(albums
        .json
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["title"] == "Goa"));
    assert_eq!(
        a.send(
            Method::GET,
            &format!("/api/assets/{id}/thumb"),
            Some(&bob),
            None
        )
        .await
        .status,
        StatusCode::OK
    );
    assert_eq!(
        a.send(
            Method::GET,
            &format!("/api/assets/{id}/original"),
            Some(&bob),
            None
        )
        .await
        .status,
        StatusCode::OK
    );
    // Shared ≠ owned: Bob still can't delete or edit it.
    assert_eq!(
        a.send(
            Method::DELETE,
            &format!("/api/assets/{id}"),
            Some(&bob),
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let fav = a
        .send(
            Method::PATCH,
            &format!("/api/assets/{id}"),
            Some(&bob),
            Some(json!({"favorite": true})),
        )
        .await;
    assert_eq!(fav.status, StatusCode::FORBIDDEN);
    // Unshare → gone again.
    let aid = al.json["id"].as_i64().unwrap();
    a.send(
        Method::PATCH,
        &format!("/api/albums/{aid}"),
        Some(&alice),
        Some(json!({"shared": false})),
    )
    .await;
    assert_eq!(
        a.send(
            Method::GET,
            &format!("/api/assets/{id}/thumb"),
            Some(&bob),
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn files_dedup_and_trash() {
    let a = app();
    a.send(
        Method::POST,
        "/api/setup",
        None,
        Some(json!({"username": "alice", "password": "secret1"})),
    )
    .await;
    let c = a.login("alice", "secret1").await;
    let first = a
        .upload(&c, "report.pdf", b"%PDF-1.4 fake", Some("/Work/2026"))
        .await;
    let again = a
        .upload(&c, "report-copy.pdf", b"%PDF-1.4 fake", Some("/Work/2026"))
        .await;
    assert_eq!(first["asset_id"], again["asset_id"]);
    assert_eq!(again["duplicate"], true);
    let root = a
        .send(Method::GET, "/api/files?folder=/", Some(&c), None)
        .await;
    assert_eq!(root.json["folders"][0]["name"], "Work");
    let dir = a
        .send(Method::GET, "/api/files?folder=/Work/2026", Some(&c), None)
        .await;
    assert_eq!(dir.json["files"][0]["filename"], "report.pdf");
    // Path traversal in folder names is normalised away.
    let sneaky = a.upload(&c, "x.txt", b"x", Some("../../etc")).await;
    let id = sneaky["asset_id"].as_i64().unwrap();
    assert_eq!(
        a.send(Method::GET, &format!("/api/assets/{id}"), Some(&c), None)
            .await
            .json["asset"]["folder"],
        "/etc"
    );
    // Trash hides, restore brings back.
    let fid = first["asset_id"].as_i64().unwrap();
    a.send(
        Method::DELETE,
        &format!("/api/assets/{fid}"),
        Some(&c),
        None,
    )
    .await;
    assert_eq!(
        a.send(Method::GET, "/api/files?folder=/Work/2026", Some(&c), None)
            .await
            .json["files"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    a.send(
        Method::POST,
        &format!("/api/assets/{fid}/restore"),
        Some(&c),
        None,
    )
    .await;
    assert_eq!(
        a.send(Method::GET, "/api/files?folder=/Work/2026", Some(&c), None)
            .await
            .json["files"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
