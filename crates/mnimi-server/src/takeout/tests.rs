use std::io::{Cursor, Write};
use std::path::Path;

use super::*;

// ───────────── matcher ─────────────

fn c<'a>(json_name: &'a str, title: &'a str) -> Cand<'a> {
    Cand { json_name, title }
}

#[test]
fn literal_and_supplemental() {
    let cs = [
        c("a.jpg.json", "a.jpg"),
        c("b.jpg.supplemental-metadata.json", "b.jpg"),
    ];
    assert_eq!(match_sidecar("a.jpg", &cs), Some((0, MatchKind::Exact)));
    assert_eq!(match_sidecar("b.jpg", &cs), Some((1, MatchKind::Exact)));
    assert_eq!(match_sidecar("c.jpg", &cs), None);
}

#[test]
fn duplicate_counter_moves_after_extension() {
    let cs = [
        c("IMG_1.jpg.json", "IMG_1.jpg"),
        c("IMG_1.jpg(1).json", "IMG_1.jpg"),
        c("IMG_1.jpg.supplemental-metadata(2).json", "IMG_1.jpg"),
    ];
    assert_eq!(match_sidecar("IMG_1.jpg", &cs), Some((0, MatchKind::Exact)));
    assert_eq!(
        match_sidecar("IMG_1(1).jpg", &cs),
        Some((1, MatchKind::Duplicate))
    );
    assert_eq!(
        match_sidecar("IMG_1(2).jpg", &cs),
        Some((2, MatchKind::Duplicate))
    );
}

#[test]
fn edited_shares_original() {
    let cs = [c("IMG_2.jpg.supplemental-metadata.json", "IMG_2.jpg")];
    assert_eq!(
        match_sidecar("IMG_2-edited.jpg", &cs),
        Some((0, MatchKind::Edited))
    );
    assert_eq!(
        match_sidecar("IMG_2-bearbeitet.jpg", &cs),
        Some((0, MatchKind::Edited))
    );
}

#[test]
fn truncated_suffix_and_name() {
    // `.supplemental-metadata` cut short.
    let cs = [c(
        "IMG_3_with_medium_length_name.jpg.supplemental.json",
        "IMG_3_with_medium_length_name.jpg",
    )];
    assert_eq!(
        match_sidecar("IMG_3_with_medium_length_name.jpg", &cs),
        Some((0, MatchKind::Truncated))
    );
    // Media name itself cut (46-char stem).
    let long = "A_really_long_filename_for_testing_truncation_rules.jpg";
    let stem: String = long.chars().take(46).collect();
    let json = format!("{stem}.json");
    let cs = [c(&json, long)];
    assert_eq!(match_sidecar(long, &cs), Some((0, MatchKind::Truncated)));
    // Short stem must not match a different file by prefix.
    let cs = [c("IMG.json", "IMG.png")];
    assert_eq!(match_sidecar("IMG_9999.jpg", &cs), None);
}

#[test]
fn extension_dropped_title_and_live_photo() {
    assert_eq!(
        match_sidecar("IMG_7.jpg", &[c("IMG_7.json", "IMG_7.jpg")]),
        Some((0, MatchKind::Truncated))
    );
    assert_eq!(
        match_sidecar("renamed.jpg", &[c("weird-name.json", "renamed.jpg")]),
        Some((0, MatchKind::Title))
    );
    assert_eq!(
        match_sidecar("IMG_8.MP4", &[c("IMG_8.HEIC.json", "IMG_8.HEIC")]),
        Some((0, MatchKind::LivePhoto))
    );
}

#[test]
fn literal_parens_in_original_name() {
    let cs = [c("party (1).jpg.json", "party (1).jpg")];
    assert_eq!(
        match_sidecar("party (1).jpg", &cs),
        Some((0, MatchKind::Exact))
    );
}

#[test]
fn tz_parsing() {
    assert_eq!(parse_tz("+05:30").unwrap(), Some(330));
    assert_eq!(parse_tz("-0800").unwrap(), Some(-480));
    assert_eq!(parse_tz("UTC").unwrap(), Some(0));
    assert_eq!(parse_tz("local").unwrap(), None);
    assert!(parse_tz("5").is_err());
}

#[test]
fn folders() {
    assert!(is_date_folder("Photos from 2019"));
    assert!(is_date_folder("Fotos von 2020"));
    assert!(!is_date_folder("Trip to Goa"));
    assert!(!is_date_folder("Goa 2019"));
    assert!(is_album_folder("Trip to Goa"));
    assert!(!is_album_folder("Photos from 2019"));
    assert!(!is_album_folder("Archive"));
}

// ───────────── fixtures ─────────────

/// Distinct little JPEG; with `exif_dt` it carries DateTimeOriginal.
fn jpeg(seed: u8, exif_dt: Option<&str>) -> Vec<u8> {
    let img = image::RgbImage::from_fn(16, 12, |x, y| {
        image::Rgb([seed, (x * 9) as u8, (y * 13) as u8])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode_image(&img)
        .unwrap();
    let Some(dt) = exif_dt else { return out };
    let field = exif::Field {
        tag: exif::Tag::DateTimeOriginal,
        ifd_num: exif::In::PRIMARY,
        value: exif::Value::Ascii(vec![dt.as_bytes().to_vec()]),
    };
    let mut w = exif::experimental::Writer::new();
    w.push_field(&field);
    let mut tiff = Cursor::new(Vec::new());
    w.write(&mut tiff, false).unwrap();
    let tiff = tiff.into_inner();
    let mut app1 = vec![0xFF, 0xE1];
    app1.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);
    let mut jpg = out[..2].to_vec();
    jpg.extend_from_slice(&app1);
    jpg.extend_from_slice(&out[2..]);
    jpg
}

fn sidecar(title: &str, taken: i64, extra: serde_json::Value) -> Vec<u8> {
    let mut v = serde_json::json!({
        "title": title,
        "photoTakenTime": { "timestamp": taken.to_string(), "formatted": "" },
        "creationTime": { "timestamp": "1700000000" },
        "geoData": { "latitude": 0.0, "longitude": 0.0, "altitude": 0.0 },
        "url": "https://photos.google.com/photo/x",
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in e {
            o.insert(k.clone(), val.clone());
        }
    }
    serde_json::to_vec(&v).unwrap()
}

const P19: &str = "Takeout/Google Photos/Photos from 2019";
const P20: &str = "Takeout/Google Photos/Photos from 2020";
const GOA: &str = "Takeout/Google Photos/Trip to Goa";
const LONG: &str = "A_really_long_filename_for_testing_truncation_rules.jpg";

/// (path, bytes, is_sidecar_or_meta)
fn fixture() -> Vec<(String, Vec<u8>, bool)> {
    let exif_photo = jpeg(10, Some("2019:07:04 18:30:00"));
    let long_stem: String = LONG.chars().take(46).collect();
    vec![
        // EXIF wins over the sidecar date; sidecar adds GPS + favourite + caption + people.
        (
            format!("{P19}/IMG_20190704_183000.jpg"),
            exif_photo.clone(),
            false,
        ),
        (
            format!("{P19}/IMG_20190704_183000.jpg.supplemental-metadata.json"),
            sidecar(
                "IMG_20190704_183000.jpg",
                1_500_000_000,
                serde_json::json!({"geoData": {"latitude": 15.5, "longitude": 73.8}, "favorited": true,
                                   "description": "sunset at the beach", "people": [{"name": "Priya"}]}),
            ),
            true,
        ),
        // No EXIF: sidecar date (2020-01-01T12:00:00Z) becomes 17:30 wall at +05:30.
        (format!("{P20}/no_exif_photo.jpg"), jpeg(20, None), false),
        (
            format!("{P20}/no_exif_photo.jpg.json"),
            sidecar("no_exif_photo.jpg", 1_577_880_000, serde_json::json!({})),
            true,
        ),
        // Truncated sidecar name.
        (format!("{P20}/{LONG}"), jpeg(21, None), false),
        (
            format!("{P20}/{long_stem}.json"),
            sidecar(LONG, 1_577_966_400, serde_json::json!({})),
            true,
        ),
        // Duplicates.
        (format!("{P20}/IMG_1.jpg"), jpeg(22, None), false),
        (format!("{P20}/IMG_1(1).jpg"), jpeg(23, None), false),
        (
            format!("{P20}/IMG_1.jpg.json"),
            sidecar("IMG_1.jpg", 1_580_000_000, serde_json::json!({})),
            true,
        ),
        (
            format!("{P20}/IMG_1.jpg(1).json"),
            sidecar("IMG_1.jpg", 1_590_000_000, serde_json::json!({})),
            true,
        ),
        // Edited copy shares the original's sidecar.
        (format!("{P20}/IMG_2.jpg"), jpeg(24, None), false),
        (format!("{P20}/IMG_2-edited.jpg"), jpeg(25, None), false),
        (
            format!("{P20}/IMG_2.jpg.supplemental-metadata.json"),
            sidecar("IMG_2.jpg", 1_600_000_000, serde_json::json!({})),
            true,
        ),
        // Trashed → skipped.
        (format!("{P20}/trash_me.jpg"), jpeg(26, None), false),
        (
            format!("{P20}/trash_me.jpg.json"),
            sidecar(
                "trash_me.jpg",
                1_600_000_000,
                serde_json::json!({"trashed": true}),
            ),
            true,
        ),
        // Zero geo stays empty; device folder classifies as screenshot.
        (format!("{P20}/shot.png"), jpeg(27, None), false),
        (
            format!("{P20}/shot.png.json"),
            sidecar(
                "shot.png",
                1_600_100_000,
                serde_json::json!({"googlePhotosOrigin": {"mobileUpload": {"deviceFolder": {"localFolderName": "Screenshots"}}}}),
            ),
            true,
        ),
        // Unmatched media, orphan sidecar.
        (format!("{P20}/random.jpg"), jpeg(28, None), false),
        (
            format!("{P20}/lost.jpg.json"),
            sidecar("lost.jpg", 1_600_000_000, serde_json::json!({})),
            true,
        ),
        // Album: the same bytes as the 2019 photo (dedup → one asset, one link).
        (format!("{GOA}/IMG_20190704_183000.jpg"), exif_photo, false),
        (
            format!("{GOA}/IMG_20190704_183000.jpg.supplemental-metadata.json"),
            sidecar(
                "IMG_20190704_183000.jpg",
                1_500_000_000,
                serde_json::json!({}),
            ),
            true,
        ),
        (
            format!("{GOA}/metadata.json"),
            serde_json::to_vec(
                &serde_json::json!({"title": "Trip to Goa", "description": "Dec 2019"}),
            )
            .unwrap(),
            true,
        ),
        // Drive.
        (
            "Takeout/Drive/Docs/notes.txt".into(),
            b"hello drive".to_vec(),
            true,
        ),
        // Another product: ignored.
        ("Takeout/Keep/note.html".into(), b"<p>x</p>".to_vec(), true),
    ]
}

fn write_dir(root: &Path, files: &[(String, Vec<u8>, bool)]) {
    for (p, bytes, _) in files {
        let full = root.join(p);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
}

fn write_zip(path: &Path, files: &[&(String, Vec<u8>, bool)]) {
    let mut z = zip::ZipWriter::new(File::create(path).unwrap());
    let opt = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (p, bytes, _) in files {
        z.start_file(p.as_str(), opt).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}

fn setup() -> (tempfile::TempDir, Db, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("data")).unwrap();
    let db = Db::open(&store.db_path()).unwrap();
    db.with(|c| crate::auth::create_user(c, "vansh", "", "secret1", true).map(|_| ()))
        .unwrap();
    (dir, db, store)
}

fn opts(inputs: Vec<std::path::PathBuf>) -> Opts {
    Opts {
        inputs,
        username: "vansh".into(),
        tz_offset_min: Some(330),
        reports_dir: None,
    }
}

fn wall(db: &Db, name: &str) -> (String, String) {
    db.with(|c| {
        c.query_row(
            "SELECT datetime(taken_at,'unixepoch'), taken_src FROM assets WHERE filename=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    })
}

fn check(db: &Db, rep: &Report) {
    // 11 media files minus 1 trashed = 10 imported, one of them (Goa) a duplicate.
    assert_eq!(rep.media_new, 9, "{rep:#?}");
    assert_eq!(rep.media_duplicate, 1, "{rep:#?}");
    assert_eq!(rep.skipped_trashed, 1);
    assert_eq!(rep.files_new, 1);
    assert_eq!(rep.media_unmatched, 1, "{rep:#?}");
    assert_eq!(rep.sidecars_orphan, 1, "{rep:#?}");
    assert_eq!(rep.albums_created, 1);
    assert_eq!(rep.album_links, 1);
    assert_eq!(rep.skipped_other, 1);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);

    assert_eq!(
        wall(db, "IMG_20190704_183000.jpg"),
        ("2019-07-04 18:30:00".into(), "exif".into())
    );
    assert_eq!(
        wall(db, "no_exif_photo.jpg"),
        ("2020-01-01 17:30:00".into(), "takeout".into())
    );
    assert_eq!(wall(db, LONG).1, "takeout");
    assert_eq!(wall(db, "IMG_1.jpg").0, "2020-01-26 06:23:20");
    assert_eq!(wall(db, "IMG_1(1).jpg").0, "2020-05-21 00:10:00");
    assert_eq!(wall(db, "IMG_2-edited.jpg"), wall(db, "IMG_2.jpg"));

    db.with(|c| {
        let (lat, fav, desc): (Option<f64>, bool, Option<String>) = c
            .query_row("SELECT lat, favorite, description FROM assets WHERE filename='IMG_20190704_183000.jpg'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(lat, Some(15.5));
        assert!(fav);
        assert_eq!(desc.as_deref(), Some("sunset at the beach"));
        let lat0: Option<f64> = c.query_row("SELECT lat FROM assets WHERE filename='shot.png'", [], |r| r.get(0)).unwrap();
        assert_eq!(lat0, None);
        let kind: String = c.query_row("SELECT source_kind FROM assets WHERE filename='shot.png'", [], |r| r.get(0)).unwrap();
        assert_eq!(kind, "screenshot");
        let trashed: i64 = c.query_row("SELECT COUNT(*) FROM assets WHERE filename='trash_me.jpg'", [], |r| r.get(0)).unwrap();
        assert_eq!(trashed, 0);
        let (title, n): (String, i64) = c
            .query_row("SELECT al.title, COUNT(aa.asset_id) FROM albums al JOIN album_assets aa ON aa.album_id=al.id GROUP BY al.id", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((title.as_str(), n), ("Trip to Goa", 1));
        let folder: String = c.query_row("SELECT folder FROM assets WHERE filename='notes.txt'", [], |r| r.get(0)).unwrap();
        assert_eq!(folder, "/Drive/Docs");
        // Caption + people are searchable.
        let hits: i64 = c.query_row("SELECT COUNT(*) FROM assets_fts WHERE assets_fts MATCH '\"priya\"'", [], |r| r.get(0)).unwrap();
        assert_eq!(hits, 1);
    });
}

#[test]
fn imports_an_extracted_folder_and_is_idempotent() {
    let (dir, db, store) = setup();
    let root = dir.path().join("export");
    write_dir(&root, &fixture());
    let rep = run(&db, &store, &opts(vec![root.clone()]), &mut |_| {}).unwrap();
    check(&db, &rep);

    let again = run(&db, &store, &opts(vec![root]), &mut |_| {}).unwrap();
    assert_eq!(again.media_new, 0);
    assert_eq!(again.files_new, 0);
    assert_eq!(again.albums_created, 0);
    assert_eq!(again.album_links, 0);
}

#[test]
fn imports_split_zip_parts_with_sidecars_in_another_part() {
    let (dir, db, store) = setup();
    let files = fixture();
    // Part 1: all media. Part 2: every sidecar/metadata + Drive + Keep.
    let media: Vec<_> = files.iter().filter(|f| !f.2).collect();
    let meta: Vec<_> = files.iter().filter(|f| f.2).collect();
    let z1 = dir.path().join("takeout-20261201T000000Z-001.zip");
    let z2 = dir.path().join("takeout-20261201T000000Z-002.zip");
    write_zip(&z1, &media);
    write_zip(&z2, &meta);
    let rep = run(
        &db,
        &store,
        &opts(vec![z1.clone(), z2.clone()]),
        &mut |_| {},
    )
    .unwrap();
    check(&db, &rep);
    let again = run(&db, &store, &opts(vec![z1, z2]), &mut |_| {}).unwrap();
    assert_eq!(again.media_new + again.files_new, 0);
}

/// Everything a user would see, in a comparable form (live assets only).
fn snapshot(db: &Db) -> Vec<String> {
    db.with(|c| {
        let mut out: Vec<String> = c
            .prepare(
                "SELECT a.filename, a.taken_at, a.taken_src, a.lat, a.lon, a.favorite, a.description,
                        a.source_path, a.source_kind,
                        (SELECT group_concat(name, ',') FROM asset_people p WHERE p.asset_id=a.id)
                 FROM assets a WHERE a.trashed_at IS NULL",
            )
            .unwrap()
            .query_map([], |r| {
                Ok(format!(
                    "{}|{}|{}|{:?}|{:?}|{}|{:?}|{:?}|{}|{:?}",
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<f64>>(4)?,
                    r.get::<_, bool>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let albums: Vec<String> = c
            .prepare(
                "SELECT al.title || '|' || COALESCE(al.description,'') || '|' ||
                        (SELECT group_concat(a.filename, ',') FROM album_assets aa JOIN assets a ON a.id=aa.asset_id
                         WHERE aa.album_id=al.id)
                 FROM albums al",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        out.extend(albums.into_iter().map(|a| format!("album {a}")));
        let hits: i64 = c
            .query_row("SELECT COUNT(*) FROM assets_fts WHERE assets_fts MATCH '\"priya\" OR \"screenshots\"'", [], |r| r.get(0))
            .unwrap();
        out.push(format!("fts {hits}"));
        out.sort();
        out
    })
}

/// A big export imported a part at a time (deleting parts in between) must
/// end up exactly like importing all parts together, in either order.
#[test]
fn batches_in_any_order_match_a_single_run() {
    // Album title differs from its folder name, so a late metadata.json has
    // to rename the album made in an earlier batch.
    let files: Vec<_> = fixture()
        .into_iter()
        .map(|(p, b, m)| {
            if p == format!("{GOA}/metadata.json") {
                let v =
                    serde_json::json!({"title": "Goa, with the gang", "description": "Dec 2019"});
                (p, serde_json::to_vec(&v).unwrap(), m)
            } else {
                (p, b, m)
            }
        })
        .collect();
    let media: Vec<_> = files.iter().filter(|f| !f.2).collect();
    let meta: Vec<_> = files.iter().filter(|f| f.2).collect();

    let (d0, db0, st0) = setup();
    let (za, zb) = (d0.path().join("a.zip"), d0.path().join("b.zip"));
    write_zip(&za, &media);
    write_zip(&zb, &meta);
    run(&db0, &st0, &opts(vec![za.clone(), zb.clone()]), &mut |_| {}).unwrap();
    let want = snapshot(&db0);

    for (first, second, media_first) in [(&za, &zb, true), (&zb, &za, false)] {
        let (_d, db, st) = setup();
        let r1 = run(&db, &st, &opts(vec![first.clone()]), &mut |_| {}).unwrap();
        if media_first {
            // Nothing to match yet: every photo waits for its sidecar.
            assert_eq!(r1.media_unmatched, 11, "{r1:#?}");
        } else {
            assert_eq!(r1.media_unmatched, 0);
        }
        let r2 = run(&db, &st, &opts(vec![second.clone()]), &mut |_| {}).unwrap();
        assert!(r2.errors.is_empty(), "{:?}", r2.errors);
        assert_eq!(r2.media_unmatched, 1, "media_first={media_first} {r2:#?}");
        assert_eq!(r2.sidecars_orphan, 1, "media_first={media_first} {r2:#?}");
        assert_eq!(r2.resolved_from_earlier, if media_first { 10 } else { 0 });
        let got = snapshot(&db);
        assert_eq!(got, want, "media_first={media_first}");
        assert!(
            got.iter()
                .any(|l| l.starts_with("album Goa, with the gang|Dec 2019|")),
            "{got:#?}"
        );
        assert!(
            got.iter()
                .any(|l| l.starts_with("shot.png|") && l.contains("screenshot")),
            "{got:#?}"
        );
        // A photo Google had in the bin can only be binned once we learn that.
        let binned: i64 = db.with(|c| {
            c.query_row("SELECT COUNT(*) FROM assets WHERE filename='trash_me.jpg' AND trashed_at IS NOT NULL", [], |r| r.get(0))
                .unwrap()
        });
        assert_eq!(binned, media_first as i64);
    }
}
