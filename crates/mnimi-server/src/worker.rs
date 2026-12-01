//! In-process background worker. Today: thumbnails. Tomorrow: faces, CLIP, OCR
//! (and a remote `mnimi worker` that claims the same jobs over HTTP).

use std::sync::Arc;
use std::time::Duration;

use rusqlite::params;
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::db::Db;
use crate::error::ApiError;
use crate::media;
use crate::store::{Store, ThumbSize};

pub fn spawn(db: Db, store: Store, notify: Arc<Notify>) {
    let parallel = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).max(1))
        .unwrap_or(1);
    tokio::spawn(async move {
        // Jobs left 'running' by a crash go back to the queue.
        let _ = db
            .call(|c| Ok(c.execute("UPDATE jobs SET state='pending' WHERE state='running'", [])?))
            .await;
        loop {
            let batch = claim(&db, parallel as i64 * 4).await.unwrap_or_default();
            if batch.is_empty() {
                tokio::select! {
                    _ = notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {}
                }
                continue;
            }
            let mut set = JoinSet::new();
            for job in batch {
                while set.len() >= parallel {
                    finish(&db, set.join_next().await).await;
                }
                let store = store.clone();
                set.spawn_blocking(move || {
                    let src = store.blob_path(&job.hash);
                    let mut err = None;
                    for size in [ThumbSize::Sm, ThumbSize::Lg] {
                        let dst = store.thumb_path(&job.hash, size);
                        if dst.exists() {
                            continue;
                        }
                        if let Err(e) =
                            media::make_thumb(&src, &job.mime, job.orientation, size, &dst)
                        {
                            err = Some(format!("{e:#}"));
                            break;
                        }
                    }
                    (job.id, err)
                });
            }
            while let Some(r) = set.join_next().await {
                finish(&db, Some(r)).await;
            }
        }
    });
}

struct Job {
    id: i64,
    hash: String,
    mime: String,
    orientation: Option<u32>,
}

async fn claim(db: &Db, n: i64) -> Result<Vec<Job>, ApiError> {
    db.call(move |c| {
        let tx = c.transaction()?;
        let jobs = {
            let mut s = tx.prepare(
                "SELECT j.id, a.blob_hash, a.mime, a.orientation FROM jobs j JOIN assets a ON a.id=j.asset_id
                 WHERE j.state='pending' AND j.kind='thumb' ORDER BY a.taken_at DESC LIMIT ?1",
            )?;
            let v = s
                .query_map(params![n], |r| Ok(Job { id: r.get(0)?, hash: r.get(1)?, mime: r.get(2)?, orientation: r.get(3)? }))?
                .collect::<Result<Vec<_>, _>>()?;
            v
        };
        for j in &jobs {
            tx.execute("UPDATE jobs SET state='running', attempts=attempts+1 WHERE id=?1", params![j.id])?;
        }
        tx.commit()?;
        Ok(jobs)
    })
    .await
}

async fn finish(db: &Db, r: Option<Result<(i64, Option<String>), tokio::task::JoinError>>) {
    let Some(Ok((id, err))) = r else { return };
    if let Some(e) = &err {
        tracing::warn!("thumb job {id}: {e}");
    }
    let _ = db
        .call(move |c| {
            Ok(c.execute(
                "UPDATE jobs SET state=?1, error=?2 WHERE id=?3",
                params![if err.is_some() { "failed" } else { "done" }, err, id],
            )?)
        })
        .await;
}
