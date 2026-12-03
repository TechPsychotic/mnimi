//! Google Takeout importer — the road off Google Photos / Drive.
//!
//! Reads an extracted Takeout folder *or the `takeout-*.zip` parts in place*
//! (no extraction: that would double disk use on a Pi). Takeout splits an
//! export across parts and a media file's JSON sidecar may sit in a different
//! part, so this runs in two passes:
//!
//! 1. index every JSON under Google Photos (small) — media sidecars and album
//!    `metadata.json`;
//! 2. stream each media file into the store, match it to its sidecar, merge
//!    the metadata (date, place, favourite, caption, people, origin folder) and
//!    add it to its album.
//!
//! Re-running is safe: content hashing makes every already-imported file a
//! duplicate, album links are idempotent, and sidecar metadata only fills gaps.
//!
//! Runs remember each other (schema v4: `takeout_sidecars`, `takeout_pending`,
//! `takeout_albums`), so an export too big to keep on disk at once can be
//! imported a few parts at a time, in any order, deleting parts as you go: a
//! sidecar seen earlier matches media imported later, media imported without
//! its sidecar is fixed up when the sidecar arrives, and an album created
//! under its folder name gets its real title once `metadata.json` shows up.
//!
//! Sidecar naming has changed across export eras; see [`match_sidecar`].

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use chrono::{Local, Offset, TimeZone};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{now, reindex_fts, Db};
use crate::ingest::{self, Provenance};
use crate::media;
use crate::store::Store;

pub struct Opts {
    /// Extracted Takeout folders and/or `takeout-*.zip` parts.
    pub inputs: Vec<PathBuf>,
    pub username: String,
    /// Fixed UTC offset (minutes) for converting sidecar UTC times to wall
    /// clock. `None` = this machine's local zone at each photo's instant.
    pub tz_offset_min: Option<i64>,
    /// Where to write the JSON report (`None` = don't write one).
    pub reports_dir: Option<PathBuf>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Report {
    pub media_new: u64,
    pub media_duplicate: u64,
    pub files_new: u64,
    pub files_duplicate: u64,
    pub sidecars_matched: u64,
    /// Photos from earlier runs whose sidecar turned up in this one.
    pub resolved_from_earlier: u64,
    /// How sidecars were matched (exact, truncated, duplicate, edited, title, live_photo).
    pub matched_by: BTreeMap<String, u64>,
    /// Across all your Takeout imports so far: photos still waiting for a
    /// sidecar (it may be in a part not imported yet) …
    pub media_unmatched: u64,
    pub unmatched_examples: Vec<String>,
    /// … and sidecars no photo has matched yet.
    pub sidecars_orphan: u64,
    pub orphan_examples: Vec<String>,
    pub albums_created: u64,
    pub album_links: u64,
    pub skipped_trashed: u64,
    /// Entries outside Google Photos / Drive (Keep, Mail, …) and archive HTML.
    pub skipped_other: u64,
    pub errors: Vec<String>,
    pub entries_total: u64,
    pub entries_done: u64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub report_path: Option<String>,
}

const EXAMPLES: usize = 50;

// ───────────────────────────── sidecar matching ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    Exact,
    Truncated,
    Duplicate,
    Edited,
    Title,
    LivePhoto,
}

impl MatchKind {
    fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Truncated => "truncated",
            Self::Duplicate => "duplicate",
            Self::Edited => "edited",
            Self::Title => "title",
            Self::LivePhoto => "live_photo",
        }
    }
}

/// A sidecar as the matcher sees it: its file name and its `title` field
/// (the original media file name).
#[derive(Debug, Clone, Copy)]
pub struct Cand<'a> {
    pub json_name: &'a str,
    pub title: &'a str,
}

const SUPP: &str = ".supplemental-metadata";
/// Localised "-edited" suffixes Google appends to edited copies.
const EDITED: &[&str] = &[
    "-edited",
    "-bearbeitet",
    "-modifié",
    "-editado",
    "-modificato",
    "-bewerkt",
    "-redigeret",
    "-muokattu",
    "-edytowane",
];

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// `"x(n)"` → `("x", Some(n))`.
fn split_trailing_dup(s: &str) -> (&str, Option<u32>) {
    if let Some(stripped) = s.strip_suffix(')') {
        if let Some(open) = stripped.rfind('(') {
            if let Ok(n) = stripped[open + 1..].parse::<u32>() {
                return (&s[..open], Some(n));
            }
        }
    }
    (s, None)
}

/// Media `"IMG(1).jpg"` → (`"IMG.jpg"`, Some(1)).
fn split_media_dup(name: &str) -> (String, Option<u32>) {
    let (stem, ext) = split_ext(name);
    match split_trailing_dup(stem) {
        (base, Some(n)) => (format!("{base}{ext}"), Some(n)),
        _ => (name.to_string(), None),
    }
}

/// `"IMG-edited.jpg"` → (`"IMG.jpg"`, true).
fn strip_edited(name: &str) -> (String, bool) {
    let (stem, ext) = split_ext(name);
    for suf in EDITED {
        if let Some(base) = stem.strip_suffix(suf) {
            return (format!("{base}{ext}"), true);
        }
    }
    (name.to_string(), false)
}

fn is_video_name(name: &str) -> bool {
    media::media_of(&media::guess_mime(name)) == "video"
}

/// Find the sidecar for media file `media` among the sidecars in its folder.
///
/// Rules, in order (each covers an export era):
/// * literal: `IMG.jpg.json`, `IMG.jpg.supplemental-metadata.json`;
/// * duplicates: media `IMG(1).jpg` ↔ `IMG.jpg(1).json` (the counter moves
///   after the extension, also after `.supplemental-metadata`);
/// * edited copies `IMG-edited.jpg` share the original's sidecar;
/// * truncation: Google caps the sidecar stem (~46–51 chars), cutting into the
///   `.supplemental-metadata` suffix or the media name itself;
/// * extension dropped: `IMG.json` for `IMG.jpg`;
/// * fallback by the sidecar's `title` (unique, non-duplicate only);
/// * live photos: `IMG.MP4` borrows `IMG.HEIC`'s sidecar.
///
/// Anything else is reported as unmatched rather than guessed.
pub fn match_sidecar(media: &str, cands: &[Cand]) -> Option<(usize, MatchKind)> {
    let parsed: Vec<(&str, Option<u32>)> = cands
        .iter()
        .map(|c| {
            let stem = c.json_name.strip_suffix(".json").unwrap_or(c.json_name);
            split_trailing_dup(stem)
        })
        .collect();

    // 1. Literal (also covers original names that really contain "(1)").
    for (i, (stem, jdup)) in parsed.iter().enumerate() {
        if jdup.is_none() && (*stem == media || stem.strip_suffix(SUPP) == Some(media)) {
            return Some((i, MatchKind::Exact));
        }
    }

    let (base, dup) = split_media_dup(media);
    let (orig, edited) = strip_edited(&base);
    let full = format!("{orig}{SUPP}");
    let kind = |exact: bool| {
        if edited {
            MatchKind::Edited
        } else if dup.is_some() {
            MatchKind::Duplicate
        } else if exact {
            MatchKind::Exact
        } else {
            MatchKind::Truncated
        }
    };

    // 2. Name-based, respecting the duplicate counter.
    let mut truncated: Option<(usize, usize)> = None; // (index, stem len) — prefer longest
    let mut no_ext: Option<usize> = None;
    let orig_stem = split_ext(&orig).0;
    for (i, (stem, jdup)) in parsed.iter().enumerate() {
        if *jdup != dup {
            continue;
        }
        if *stem == orig || *stem == full {
            return Some((i, kind(true)));
        }
        let n = stem.chars().count();
        if full.starts_with(stem)
            && (stem.starts_with(&format!("{orig}.")) || n >= 40)
            && truncated.is_none_or(|(_, l)| n > l)
        {
            truncated = Some((i, n));
        }
        if *stem == orig_stem {
            no_ext = Some(i);
        }
    }
    if let Some((i, _)) = truncated {
        return Some((i, kind(false)));
    }
    if let Some(i) = no_ext {
        return Some((i, kind(false)));
    }

    // 3. By title (the original file name), when unambiguous.
    if dup.is_none() {
        let hits: Vec<usize> = cands
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.title == orig
                    || (orig_stem.chars().count() >= 40
                        && split_ext(c.title).0.starts_with(orig_stem))
            })
            .map(|(i, _)| i)
            .collect();
        if hits.len() == 1 {
            return Some((
                hits[0],
                if edited {
                    MatchKind::Edited
                } else {
                    MatchKind::Title
                },
            ));
        }
    }

    // 4. Live photo video ↔ still's sidecar (same stem, any extension).
    if is_video_name(&orig) {
        for (i, (stem, jdup)) in parsed.iter().enumerate() {
            let s = stem.strip_suffix(SUPP).unwrap_or(stem);
            if *jdup == dup && split_ext(s).0 == orig_stem && !is_video_name(s) {
                return Some((i, MatchKind::LivePhoto));
            }
        }
    }
    None
}

// ───────────────────────────── sources ─────────────────────────────

enum Src {
    Dir,
    Zip(Box<zip::ZipArchive<File>>),
}

#[derive(Debug, Clone)]
enum Key {
    Path(PathBuf),
    Index(usize),
}

#[derive(Debug, Clone)]
struct Entry {
    src: usize,
    key: Key,
    /// Path inside the export with the leading `…/Takeout/` removed, `/`-separated.
    rel: String,
    /// The input had a `Takeout/` root (so unknown top folders are other products).
    rooted: bool,
}

struct Sources(Vec<Src>);

impl Sources {
    fn open(inputs: &[PathBuf]) -> anyhow::Result<(Self, Vec<Entry>)> {
        let mut srcs = Vec::new();
        let mut entries = Vec::new();
        for p in inputs {
            let si = srcs.len();
            if p.is_dir() {
                let root = p.canonicalize()?;
                for e in walkdir::WalkDir::new(&root)
                    .follow_links(false)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    if !e.file_type().is_file() {
                        continue;
                    }
                    let rel = e
                        .path()
                        .strip_prefix(&root)
                        .unwrap_or(e.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let (rel, rooted) = strip_takeout(&rel);
                    entries.push(Entry {
                        src: si,
                        key: Key::Path(e.path().to_path_buf()),
                        rel,
                        rooted,
                    });
                }
                srcs.push(Src::Dir);
            } else {
                let f = File::open(p).with_context(|| format!("open {}", p.display()))?;
                let mut z = zip::ZipArchive::new(f)
                    .with_context(|| format!("{} is not a zip or folder", p.display()))?;
                for i in 0..z.len() {
                    let zf = z.by_index(i)?;
                    if zf.is_dir() {
                        continue;
                    }
                    let name = zf.name()?.replace('\\', "/");
                    let (rel, rooted) = strip_takeout(&name);
                    entries.push(Entry {
                        src: si,
                        key: Key::Index(i),
                        rel,
                        rooted,
                    });
                }
                srcs.push(Src::Zip(Box::new(z)));
            }
        }
        Ok((Self(srcs), entries))
    }

    fn read<T>(
        &mut self,
        e: &Entry,
        f: impl FnOnce(&mut dyn Read) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        match (&mut self.0[e.src], &e.key) {
            (Src::Dir, Key::Path(p)) => f(&mut File::open(p)?),
            (Src::Zip(z), Key::Index(i)) => f(&mut z.by_index(*i)?),
            _ => bail!("entry/source mismatch"),
        }
    }
}

fn strip_takeout(p: &str) -> (String, bool) {
    let p = p.trim_start_matches('/');
    if let Some(rest) = p.strip_prefix("Takeout/") {
        return (rest.to_string(), true);
    }
    match p.find("/Takeout/") {
        Some(i) => (p[i + 9..].to_string(), true),
        None => (p.to_string(), false),
    }
}

enum Area {
    /// `folder` is the album/date folder under Google Photos.
    Photos {
        folder: String,
        name: String,
    },
    /// `dir` is the path under Drive.
    Drive {
        dir: String,
        name: String,
    },
    Other,
}

fn is_photos_root(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains("photo") || l.contains("foto")
}

fn classify(e: &Entry) -> Area {
    let comps: Vec<&str> = e.rel.split('/').filter(|c| !c.is_empty()).collect();
    let Some((name, dirs)) = comps.split_last() else {
        return Area::Other;
    };
    let name = name.to_string();
    match dirs.first() {
        Some(root) if is_photos_root(root) => Area::Photos {
            folder: dirs[1..].join("/"),
            name,
        },
        Some(root) if *root == "Drive" || *root == "Google Drive" => Area::Drive {
            dir: dirs[1..].join("/"),
            name,
        },
        // Pointed straight at a Google Photos folder (no Takeout root).
        _ if !e.rooted => Area::Photos {
            folder: dirs.join("/"),
            name,
        },
        _ => Area::Other,
    }
}

/// "Photos from 2019" (and localised forms) are date buckets, not albums.
fn is_date_folder(folder: &str) -> bool {
    let words: Vec<&str> = folder.split_whitespace().collect();
    let year = words
        .last()
        .and_then(|w| w.parse::<u32>().ok())
        .is_some_and(|y| (1900..=2100).contains(&y));
    year && words.len() <= 4 && is_photos_root(words[0])
}

fn is_trash_folder(folder: &str) -> bool {
    matches!(
        folder,
        "Trash" | "Bin" | "Papierkorb" | "Corbeille" | "Papelera" | "Cestino"
    )
}

fn is_album_folder(folder: &str) -> bool {
    !folder.is_empty()
        && !is_date_folder(folder)
        && !is_trash_folder(folder)
        && !matches!(folder, "Archive" | "Failed Videos" | "Locked Folder")
}

// ───────────────────────────── sidecars ─────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Sidecar {
    json_name: String,
    title: String,
    taken_utc: Option<i64>,
    lat: Option<f64>,
    lon: Option<f64>,
    description: Option<String>,
    favorited: bool,
    trashed: bool,
    people: Vec<String>,
    device_folder: Option<String>,
}

fn ts(v: &serde_json::Value) -> Option<i64> {
    let t = &v["timestamp"];
    t.as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| t.as_i64())
        .filter(|t| *t > 0)
}

fn geo(v: &serde_json::Value) -> Option<(f64, f64)> {
    let (la, lo) = (v["latitude"].as_f64()?, v["longitude"].as_f64()?);
    (la.abs() > 1e-7 || lo.abs() > 1e-7).then_some((la, lo))
}

fn parse_sidecar(json_name: &str, v: &serde_json::Value) -> Sidecar {
    let (lat, lon) = geo(&v["geoData"])
        .or_else(|| geo(&v["geoDataExif"]))
        .unzip();
    Sidecar {
        json_name: json_name.to_string(),
        title: v["title"].as_str().unwrap_or_default().to_string(),
        taken_utc: ts(&v["photoTakenTime"]).or_else(|| ts(&v["creationTime"])),
        lat,
        lon,
        description: v["description"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        favorited: v["favorited"].as_bool().unwrap_or(false),
        trashed: v["trashed"].as_bool().unwrap_or(false),
        people: v["people"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| p["name"].as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        device_folder: v["googlePhotosOrigin"]["mobileUpload"]["deviceFolder"]["localFolderName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from),
    }
}

#[derive(Default)]
struct AlbumMeta {
    title: Option<String>,
    description: Option<String>,
}

// ───────────────────────────── import ─────────────────────────────

pub fn run(
    db: &Db,
    store: &Store,
    opts: &Opts,
    progress: &mut dyn FnMut(&Report),
) -> anyhow::Result<Report> {
    let mut rep = Report {
        started_at: now(),
        ..Default::default()
    };
    let uid: i64 = db
        .with(|c| {
            c.query_row(
                "SELECT id FROM users WHERE username=?1",
                params![opts.username],
                |r| r.get(0),
            )
            .optional()
        })?
        .with_context(|| format!("no user '{}'", opts.username))?;
    let device = db.with(|c| takeout_device(c, uid))?;

    let (mut srcs, entries) = Sources::open(&opts.inputs)?;
    rep.entries_total = entries.len() as u64;

    // Pass 1: sidecars + album metadata.
    let mut sidecars: HashMap<String, Vec<Sidecar>> = HashMap::new();
    let mut albums_meta: HashMap<String, AlbumMeta> = HashMap::new();
    for e in &entries {
        let Area::Photos { folder, name } = classify(e) else {
            continue;
        };
        if !name.to_lowercase().ends_with(".json") {
            continue;
        }
        let parsed = srcs.read(e, |r| {
            let mut s = String::new();
            r.take(8 << 20).read_to_string(&mut s)?;
            Ok(serde_json::from_str::<serde_json::Value>(&s)?)
        });
        let v = match parsed {
            Ok(v) => v,
            Err(err) => {
                rep.errors.push(format!("{}: {err:#}", e.rel));
                continue;
            }
        };
        if v.get("photoTakenTime").is_some()
            || (v.get("creationTime").is_some() && v.get("url").is_some())
        {
            sidecars
                .entry(folder)
                .or_default()
                .push(parse_sidecar(&name, &v));
        } else if v.get("title").is_some() {
            let m = albums_meta.entry(folder).or_default();
            if m.title.is_none() {
                m.title = v["title"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                m.description = v["description"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
            }
        }
        rep.entries_done += 1;
    }
    db.with(|c| remember(c, uid, &sidecars, &albums_meta))?;
    // Match against every sidecar seen so far, not just this run's.
    let sidecars = db.with(|c| load_sidecars(c, uid))?;
    progress(&rep);

    // Pass 2: media + Drive files.
    let mut album_ids: HashMap<String, i64> = HashMap::new();
    for (n, e) in entries.iter().enumerate() {
        let area = classify(e);
        let res = match area {
            Area::Photos { ref name, .. } if name.to_lowercase().ends_with(".json") => continue,
            Area::Photos { folder, name } => import_media(
                db,
                store,
                opts,
                &mut srcs,
                e,
                uid,
                &device,
                &folder,
                &name,
                &sidecars,
                &mut album_ids,
                &mut rep,
            ),
            Area::Drive { dir, name } => {
                import_drive(db, store, &mut srcs, e, uid, &device, &dir, &name, &mut rep)
            }
            Area::Other => {
                rep.skipped_other += 1;
                Ok(())
            }
        };
        if let Err(err) = res {
            rep.errors.push(format!("{}: {err:#}", e.rel));
        }
        rep.entries_done += 1;
        if n.is_multiple_of(25) {
            progress(&rep);
        }
    }

    db.with(|c| -> anyhow::Result<()> {
        rep.resolved_from_earlier = resolve_pending(c, uid, &sidecars, opts.tz_offset_min)?;
        outstanding(c, uid, &mut rep)
    })?;

    rep.finished_at = Some(now());
    rep.entries_done = rep.entries_total;
    if let Some(dir) = &opts.reports_dir {
        std::fs::create_dir_all(dir)?;
        let p = dir.join(format!(
            "takeout-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        std::fs::write(&p, serde_json::to_vec_pretty(&rep)?)?;
        rep.report_path = Some(p.display().to_string());
    }
    progress(&rep);
    Ok(rep)
}

fn takeout_device(c: &Connection, uid: i64) -> anyhow::Result<String> {
    let name = "Google Takeout";
    if let Some(id) = c
        .query_row(
            "SELECT id FROM devices WHERE user_id=?1 AND name=?2",
            params![uid, name],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().to_string();
    c.execute(
        "INSERT INTO devices(id,user_id,name,platform,created_at) VALUES (?1,?2,?3,'takeout',?4)",
        params![id, uid, name, now()],
    )?;
    Ok(id)
}

/// UTC instant → wall clock encoded as UTC (the `taken_at` convention).
fn to_wall(utc: i64, fixed_min: Option<i64>) -> i64 {
    let off = fixed_min.unwrap_or_else(|| {
        Local
            .timestamp_opt(utc, 0)
            .single()
            .map(|d| d.offset().fix().local_minus_utc() as i64 / 60)
            .unwrap_or(0)
    });
    utc + off * 60
}

#[allow(clippy::too_many_arguments)]
fn import_media(
    db: &Db,
    store: &Store,
    opts: &Opts,
    srcs: &mut Sources,
    e: &Entry,
    uid: i64,
    device: &str,
    folder: &str,
    name: &str,
    sidecars: &HashMap<String, Vec<Sidecar>>,
    album_ids: &mut HashMap<String, i64>,
    rep: &mut Report,
) -> anyhow::Result<()> {
    if is_trash_folder(folder) {
        rep.skipped_trashed += 1;
        return Ok(());
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".csv") {
        rep.skipped_other += 1;
        return Ok(());
    }
    let list = sidecars.get(folder).map(Vec::as_slice).unwrap_or(&[]);
    let cands: Vec<Cand> = list
        .iter()
        .map(|s| Cand {
            json_name: &s.json_name,
            title: &s.title,
        })
        .collect();
    let side = match match_sidecar(name, &cands) {
        Some((i, kind)) => {
            db.with(|c| mark_matched(c, uid, folder, &list[i].json_name))?;
            rep.sidecars_matched += 1;
            *rep.matched_by.entry(kind.label().into()).or_default() += 1;
            Some(&list[i])
        }
        None => None,
    };
    if side.is_some_and(|s| s.trashed) {
        rep.skipped_trashed += 1;
        return Ok(());
    }

    let (tmp, hash, size) = srcs.read(e, |r| store.stage_reader(r))?;
    let prov = Provenance {
        device_id: Some(device.to_string()),
        source_path: Some(
            side.and_then(|s| s.device_folder.clone())
                .unwrap_or_else(|| format!("Google Photos/{folder}")),
        ),
        mtime_ms: None, // zip/extract times are the export time, not the photo's
        tz_offset_min: None,
        folder: None,
    };
    let fixed = opts.tz_offset_min;
    db.with(|c| -> anyhow::Result<()> {
        let r = ingest::ingest(c, store, uid, &tmp, &hash, size, name, &prov);
        if r.is_err() {
            std::fs::remove_file(&tmp).ok();
        }
        let r = r?;
        if r.duplicate {
            rep.media_duplicate += 1;
        } else {
            rep.media_new += 1;
        }
        match side {
            Some(s) => {
                apply_sidecar(c, r.asset_id, s, fixed)?;
                c.execute(
                    "DELETE FROM takeout_pending WHERE user_id=?1 AND folder=?2 AND name=?3",
                    params![uid, folder, name],
                )?;
            }
            // Its sidecar may be in a part that hasn't been imported yet.
            None => {
                c.execute(
                    "INSERT INTO takeout_pending(user_id,folder,name,asset_id) VALUES (?1,?2,?3,?4)
                     ON CONFLICT(user_id,folder,name) DO UPDATE SET asset_id=excluded.asset_id",
                    params![uid, folder, name, r.asset_id],
                )?;
            }
        }
        if is_album_folder(folder) {
            let media_kind: String = c.query_row("SELECT media FROM assets WHERE id=?1", [r.asset_id], |x| x.get(0))?;
            if media_kind != "file" {
                let aid = match album_ids.get(folder) {
                    Some(id) => *id,
                    None => {
                        let id = album_for_folder(c, uid, folder, rep)?;
                        album_ids.insert(folder.to_string(), id);
                        id
                    }
                };
                rep.album_links += c.execute(
                    "INSERT OR IGNORE INTO album_assets(album_id,asset_id,added_by,added_at) VALUES (?1,?2,?3,?4)",
                    params![aid, r.asset_id, uid, now()],
                )? as u64;
            }
        }
        Ok(())
    })
}

/// Fill gaps from the sidecar; never overwrite what the file itself said
/// (EXIF date, EXIF GPS) or what the user already set.
fn apply_sidecar(c: &Connection, id: i64, s: &Sidecar, fixed: Option<i64>) -> anyhow::Result<()> {
    let (taken_src, lat, desc): (String, Option<f64>, Option<String>) = c.query_row(
        "SELECT taken_src, lat, description FROM assets WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if let Some(t) = s.taken_utc {
        if taken_src != "exif" {
            c.execute(
                "UPDATE assets SET taken_at=?1, taken_src='takeout' WHERE id=?2",
                params![to_wall(t, fixed), id],
            )?;
        }
    }
    if lat.is_none() {
        if let (Some(la), Some(lo)) = (s.lat, s.lon) {
            c.execute(
                "UPDATE assets SET lat=?1, lon=?2 WHERE id=?3",
                params![la, lo, id],
            )?;
        }
    }
    if s.favorited {
        c.execute("UPDATE assets SET favorite=1 WHERE id=?1", [id])?;
    }
    let mut text_changed = false;
    // Imported before its sidecar was seen: swap the stand-in origin for the
    // phone folder Google recorded, and re-derive screenshot/camera/etc.
    if let Some(dev) = &s.device_folder {
        let (path, filename, media_kind, has_camera): (Option<String>, String, String, bool) = c.query_row(
            "SELECT source_path, filename, media, camera_make IS NOT NULL OR camera_model IS NOT NULL FROM assets WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        if media_kind != "file"
            && path
                .as_deref()
                .is_some_and(|p| p.starts_with("Google Photos/"))
        {
            let kind = media::classify_source(Some(dev), &filename, has_camera);
            c.execute(
                "UPDATE assets SET source_path=?1, source_kind=?2 WHERE id=?3",
                params![dev, kind, id],
            )?;
            text_changed = true;
        }
    }
    if desc.is_none() {
        if let Some(d) = &s.description {
            c.execute(
                "UPDATE assets SET description=?1 WHERE id=?2",
                params![d, id],
            )?;
            text_changed = true;
        }
    }
    for p in &s.people {
        text_changed |= c.execute(
            "INSERT OR IGNORE INTO asset_people(asset_id,name,source) VALUES (?1,?2,'takeout')",
            params![id, p],
        )? > 0;
    }
    if text_changed {
        reindex_fts(c, id)?;
    }
    Ok(())
}

// ─────────────────────── memory across runs ───────────────────────

fn folder_title(folder: &str) -> String {
    folder.rsplit('/').next().unwrap_or(folder).to_string()
}

/// Persist this run's sidecars and album metadata. An album that an earlier
/// run had to name after its folder gets its real title and description now.
fn remember(
    c: &mut Connection,
    uid: i64,
    sidecars: &HashMap<String, Vec<Sidecar>>,
    albums: &HashMap<String, AlbumMeta>,
) -> anyhow::Result<()> {
    let tx = c.transaction()?;
    {
        let mut ins = tx.prepare(
            "INSERT INTO takeout_sidecars(user_id,folder,json_name,trashed,data) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(user_id,folder,json_name) DO UPDATE SET trashed=excluded.trashed, data=excluded.data",
        )?;
        for (folder, list) in sidecars {
            for s in list {
                ins.execute(params![
                    uid,
                    folder,
                    s.json_name,
                    s.trashed,
                    serde_json::to_string(s)?
                ])?;
            }
        }
    }
    for (folder, m) in albums {
        tx.execute(
            "INSERT INTO takeout_albums(user_id,folder,title,description) VALUES (?1,?2,?3,?4)
             ON CONFLICT(user_id,folder) DO UPDATE SET
               title=COALESCE(excluded.title,title), description=COALESCE(excluded.description,description)",
            params![uid, folder, m.title, m.description],
        )?;
        let album: Option<i64> = tx.query_row(
            "SELECT album_id FROM takeout_albums WHERE user_id=?1 AND folder=?2",
            params![uid, folder],
            |r| r.get(0),
        )?;
        let Some(aid) = album else { continue };
        if let Some(t) = &m.title {
            // Only if it still has the stand-in name (the user may have renamed it).
            tx.execute(
                "UPDATE albums SET title=?1 WHERE id=?2 AND title=?3",
                params![t, aid, folder_title(folder)],
            )?;
        }
        if let Some(d) = &m.description {
            tx.execute(
                "UPDATE albums SET description=?1 WHERE id=?2 AND description IS NULL",
                params![d, aid],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Every sidecar seen in any run, by folder.
fn load_sidecars(c: &Connection, uid: i64) -> anyhow::Result<HashMap<String, Vec<Sidecar>>> {
    let mut out: HashMap<String, Vec<Sidecar>> = HashMap::new();
    let mut st = c.prepare(
        "SELECT folder, data FROM takeout_sidecars WHERE user_id=?1 ORDER BY folder, json_name",
    )?;
    let rows = st.query_map([uid], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (folder, data) = row?;
        out.entry(folder)
            .or_default()
            .push(serde_json::from_str(&data)?);
    }
    Ok(out)
}

fn mark_matched(
    c: &Connection,
    uid: i64,
    folder: &str,
    json_name: &str,
) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE takeout_sidecars SET matched=1 WHERE user_id=?1 AND folder=?2 AND json_name=?3",
        params![uid, folder, json_name],
    )
}

/// Media imported in earlier runs without a sidecar: apply any that has
/// arrived since. Returns how many were resolved.
fn resolve_pending(
    c: &mut Connection,
    uid: i64,
    sidecars: &HashMap<String, Vec<Sidecar>>,
    fixed: Option<i64>,
) -> anyhow::Result<u64> {
    let tx = c.transaction()?;
    let pending: Vec<(String, String, i64)> = tx
        .prepare("SELECT folder, name, asset_id FROM takeout_pending WHERE user_id=?1")?
        .query_map([uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut n = 0;
    for (folder, name, asset_id) in pending {
        let Some(list) = sidecars.get(&folder) else {
            continue;
        };
        let cands: Vec<Cand> = list
            .iter()
            .map(|s| Cand {
                json_name: &s.json_name,
                title: &s.title,
            })
            .collect();
        let Some((i, _)) = match_sidecar(&name, &cands) else {
            continue;
        };
        let s = &list[i];
        if s.trashed {
            // Google had it in the bin; we only learned that after importing it.
            tx.execute(
                "UPDATE assets SET trashed_at=COALESCE(trashed_at, ?1) WHERE id=?2",
                params![now(), asset_id],
            )?;
        } else {
            apply_sidecar(&tx, asset_id, s, fixed)?;
        }
        mark_matched(&tx, uid, &folder, &s.json_name)?;
        tx.execute(
            "DELETE FROM takeout_pending WHERE user_id=?1 AND folder=?2 AND name=?3",
            params![uid, folder, name],
        )?;
        n += 1;
    }
    tx.commit()?;
    Ok(n)
}

/// What's still unresolved across all runs (not just this one).
fn outstanding(c: &Connection, uid: i64, rep: &mut Report) -> anyhow::Result<()> {
    rep.media_unmatched = c.query_row(
        "SELECT COUNT(*) FROM takeout_pending WHERE user_id=?1",
        [uid],
        |r| r.get::<_, i64>(0),
    )? as u64;
    rep.unmatched_examples = c
        .prepare(&format!("SELECT folder || '/' || name FROM takeout_pending WHERE user_id=?1 ORDER BY 1 LIMIT {EXAMPLES}"))?
        .query_map([uid], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    rep.sidecars_orphan = c.query_row(
        "SELECT COUNT(*) FROM takeout_sidecars WHERE user_id=?1 AND matched=0 AND trashed=0",
        [uid],
        |r| r.get::<_, i64>(0),
    )? as u64;
    rep.orphan_examples = c
        .prepare(&format!(
            "SELECT folder || '/' || json_name FROM takeout_sidecars
             WHERE user_id=?1 AND matched=0 AND trashed=0 ORDER BY 1 LIMIT {EXAMPLES}"
        ))?
        .query_map([uid], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(())
}

/// The album for a Takeout album folder: the one made for it before, else
/// one titled from its metadata.json (or the folder name until that's seen).
fn album_for_folder(
    c: &Connection,
    uid: i64,
    folder: &str,
    rep: &mut Report,
) -> anyhow::Result<i64> {
    let row: Option<(Option<i64>, Option<String>, Option<String>)> = c
        .query_row(
            "SELECT album_id, title, description FROM takeout_albums WHERE user_id=?1 AND folder=?2",
            params![uid, folder],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((Some(id), _, _)) = row {
        return Ok(id);
    }
    let (title, desc) = row.map(|(_, t, d)| (t, d)).unwrap_or_default();
    let title = title.unwrap_or_else(|| folder_title(folder));
    let id = album_for(c, uid, &title, desc.as_deref(), rep)?;
    c.execute(
        "INSERT INTO takeout_albums(user_id,folder,album_id) VALUES (?1,?2,?3)
         ON CONFLICT(user_id,folder) DO UPDATE SET album_id=excluded.album_id",
        params![uid, folder, id],
    )?;
    Ok(id)
}

fn album_for(
    c: &Connection,
    uid: i64,
    title: &str,
    description: Option<&str>,
    rep: &mut Report,
) -> anyhow::Result<i64> {
    if let Some(id) = c
        .query_row(
            "SELECT id FROM albums WHERE owner_id=?1 AND title=?2 ORDER BY id LIMIT 1",
            params![uid, title],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    c.execute(
        "INSERT INTO albums(owner_id,title,description,shared,created_at) VALUES (?1,?2,?3,0,?4)",
        params![uid, title, description, now()],
    )?;
    rep.albums_created += 1;
    Ok(c.last_insert_rowid())
}

#[allow(clippy::too_many_arguments)]
fn import_drive(
    db: &Db,
    store: &Store,
    srcs: &mut Sources,
    e: &Entry,
    uid: i64,
    device: &str,
    dir: &str,
    name: &str,
    rep: &mut Report,
) -> anyhow::Result<()> {
    let (tmp, hash, size) = srcs.read(e, |r| store.stage_reader(r))?;
    let prov = Provenance {
        device_id: Some(device.to_string()),
        source_path: Some(format!("Google Drive/{dir}")),
        mtime_ms: None,
        tz_offset_min: None,
        folder: Some(if dir.is_empty() {
            "/Drive".into()
        } else {
            format!("/Drive/{dir}")
        }),
    };
    let r = db.with(|c| ingest::ingest(c, store, uid, &tmp, &hash, size, name, &prov));
    if r.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    if r?.duplicate {
        rep.files_duplicate += 1;
    } else {
        rep.files_new += 1;
    }
    Ok(())
}

/// Parse `+05:30`, `-0800`, `UTC`, `local`.
pub fn parse_tz(s: &str) -> anyhow::Result<Option<i64>> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("local") {
        return Ok(None);
    }
    if s.eq_ignore_ascii_case("utc") || s == "Z" {
        return Ok(Some(0));
    }
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'+') => (1, &s[1..]),
        Some(b'-') => (-1, &s[1..]),
        _ => bail!("timezone must look like +05:30, -0800, UTC or local"),
    };
    let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    let (h, m) = match digits.len() {
        1 | 2 => (digits.parse::<i64>()?, 0),
        4 => (digits[..2].parse::<i64>()?, digits[2..].parse::<i64>()?),
        _ => bail!("bad timezone '{s}'"),
    };
    if h > 14 || m > 59 {
        bail!("bad timezone '{s}'");
    }
    Ok(Some(sign * (h * 60 + m)))
}

pub fn default_reports_dir(store: &Store) -> PathBuf {
    store.import_dir().join("reports")
}

pub fn input_paths(base: &Path, name: &str) -> anyhow::Result<Vec<PathBuf>> {
    // Used by the API: `name` must stay inside the import folder.
    let p = base.join(name);
    let canon = p
        .canonicalize()
        .with_context(|| format!("{name} not found in the import folder"))?;
    if !canon.starts_with(base.canonicalize()?) {
        bail!("path escapes the import folder");
    }
    Ok(vec![canon])
}

#[cfg(test)]
mod tests;
