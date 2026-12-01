//! mními — a LAN cloud for a household's photos and files.

mod api;
#[cfg(test)]
mod api_tests;
mod auth;
mod db;
mod discovery;
mod error;
mod import;
mod ingest;
mod media;
mod resumable;
mod store;
mod takeout;
mod worker;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "mnimi",
    version,
    about = "mními — LAN cloud for your photos and files"
)]
struct Cli {
    /// Data directory (originals, thumbnails, database). Put it on the big disk.
    #[arg(
        long,
        env = "MNIMI_DATA",
        default_value = "./mnimi-data",
        global = true
    )]
    data: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server.
    Serve {
        #[arg(long, env = "MNIMI_ADDR", default_value = "0.0.0.0:7070")]
        addr: SocketAddr,
        /// Built web UI (web/dist). Defaults to ./web/dist or <exe dir>/web if present.
        #[arg(long, env = "MNIMI_WEB")]
        web: Option<PathBuf>,
        /// Don't advertise the server on the LAN via mDNS (_mnimi._tcp).
        #[arg(long, env = "MNIMI_NO_MDNS")]
        no_mdns: bool,
    },
    /// Import a local folder into a user's library.
    Import {
        dir: PathBuf,
        #[arg(long)]
        user: String,
        /// Device name to attribute the files to (default "import: <folder>").
        #[arg(long)]
        device: Option<String>,
        /// Files folder for documents (default /Imported/<folder>).
        #[arg(long)]
        folder: Option<String>,
        /// Also show photos/videos in Files, mirroring the folder tree.
        #[arg(long)]
        media_in_files: bool,
    },
    /// Import a Google Takeout export: extracted folder(s) and/or the
    /// takeout-*.zip parts (read in place, no extraction needed).
    ImportTakeout {
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(long)]
        user: String,
        /// Zone for sidecar times when a photo has no EXIF date: +05:30, -0800,
        /// UTC, or "local" (default: this machine's zone at each photo's date).
        #[arg(long, default_value = "local")]
        tz: String,
    },
    /// Manage users.
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    Add {
        username: String,
        #[arg(long)]
        password: String,
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long)]
        admin: bool,
    },
    List,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mnimi=info,tower_http=warn".into()),
        )
        .init();
    let cli = Cli::parse();
    let store = store::Store::open(&cli.data)?;
    let db = db::Db::open(&store.db_path())?;

    match cli.cmd {
        Cmd::Serve { addr, web, no_mdns } => {
            let web = select_web(web);
            store.clean_stale_tmp();
            {
                // Stale resumable sessions: now, then hourly.
                let (db, store) = (db.clone(), store.clone());
                tokio::spawn(async move {
                    loop {
                        let st = store.clone();
                        if let Ok(n) = db.call(move |c| Ok(resumable::sweep(c, &st)?)).await {
                            if n > 0 {
                                tracing::info!("swept {n} stale upload sessions");
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                    }
                });
            }
            let _mdns = if no_mdns || addr.ip().is_loopback() {
                None
            } else {
                discovery::advertise(addr.port(), &store.server_id())
                    .map_err(|e| tracing::warn!("mDNS disabled: {e:#}"))
                    .ok()
            };
            let jobs = Arc::new(tokio::sync::Notify::new());
            worker::spawn(db.clone(), store.clone(), jobs.clone());
            let state = api::AppState {
                db,
                store,
                jobs,
                imports: Default::default(),
            };
            let app = api::router(state, web);
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("bind {addr}"))?;
            tracing::info!(
                "mními listening on http://{addr}  (data: {})",
                cli.data.display()
            );
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    tokio::signal::ctrl_c().await.ok();
                })
                .await?;
        }
        Cmd::Import {
            dir,
            user,
            device,
            folder,
            media_in_files,
        } => {
            let (db, store) = (db.clone(), store.clone());
            tokio::task::spawn_blocking(move || {
                import::run(
                    &db,
                    &store,
                    import::Opts {
                        dir: &dir,
                        username: &user,
                        device: device.as_deref(),
                        folder: folder.as_deref(),
                        media_in_files,
                    },
                )
            })
            .await??;
        }
        Cmd::ImportTakeout { inputs, user, tz } => {
            let tz_offset_min = takeout::parse_tz(&tz)?;
            let reports_dir = Some(takeout::default_reports_dir(&store));
            let (db, store) = (db.clone(), store.clone());
            let rep = tokio::task::spawn_blocking(move || {
                let opts = takeout::Opts {
                    inputs,
                    username: user,
                    tz_offset_min,
                    reports_dir,
                };
                let mut last = 0u64;
                takeout::run(&db, &store, &opts, &mut |r| {
                    if r.entries_done >= last + 200 || r.finished_at.is_some() {
                        last = r.entries_done;
                        eprintln!(
                            "  … {}/{} entries · {} new, {} already stored",
                            r.entries_done,
                            r.entries_total,
                            r.media_new + r.files_new,
                            r.media_duplicate + r.files_duplicate
                        );
                    }
                })
            })
            .await??;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Cmd::User {
            cmd:
                UserCmd::Add {
                    username,
                    password,
                    name,
                    admin,
                },
        } => {
            let u = db
                .with(|c| auth::create_user(c, &username, &name, &password, admin))
                .map_err(|e| anyhow::anyhow!(e.msg))?;
            println!(
                "created user {} (id {}){}",
                u.username,
                u.id,
                if u.is_admin { " [admin]" } else { "" }
            );
        }
        Cmd::User { cmd: UserCmd::List } => {
            db.with(|c| -> anyhow::Result<()> {
                let mut s = c.prepare(
                    "SELECT id, username, display_name, is_admin FROM users ORDER BY id",
                )?;
                let rows = s.query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, bool>(3)?,
                    ))
                })?;
                for r in rows {
                    let (id, u, n, a) = r?;
                    println!("{id:>3}  {u:<16} {n}{}", if a { "  [admin]" } else { "" });
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// `--web DIR` > web UI baked into the binary > a web/dist found on disk.
fn select_web(arg: Option<PathBuf>) -> api::Web {
    if let Some(dir) = arg {
        tracing::info!("web UI: {}", dir.display());
        return api::Web::Dir(dir);
    }
    #[cfg(feature = "embed-web")]
    if api::embedded_available() {
        tracing::info!("web UI: embedded");
        return api::Web::Embedded;
    }
    match default_web() {
        Some(dir) => {
            tracing::info!("web UI: {}", dir.display());
            api::Web::Dir(dir)
        }
        None => {
            tracing::warn!("no web UI found (build web/ or pass --web); API only");
            api::Web::None
        }
    }
}

fn default_web() -> Option<PathBuf> {
    let mut cands = vec![PathBuf::from("web/dist")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            cands.push(d.join("web"));
            cands.push(d.join("../../web/dist"));
        }
    }
    cands.into_iter().find(|p| p.join("index.html").exists())
}
