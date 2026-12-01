//! mními — a LAN cloud for a household's photos and files.

mod api;
mod auth;
mod db;
mod error;
mod import;
mod ingest;
mod media;
mod store;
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
        Cmd::Serve { addr, web } => {
            let web = web.or_else(default_web);
            match &web {
                Some(w) => tracing::info!("web UI: {}", w.display()),
                None => tracing::warn!("no web UI found (build web/ or pass --web); API only"),
            }
            store.clean_stale_tmp();
            let jobs = Arc::new(tokio::sync::Notify::new());
            worker::spawn(db.clone(), store.clone(), jobs.clone());
            let state = api::AppState { db, store, jobs };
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
