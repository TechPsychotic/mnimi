//! Metadata extraction (EXIF, ffprobe, filename dates), source classification,
//! and thumbnail rendering.

use std::io::BufReader;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context};
use chrono::{NaiveDate, NaiveDateTime};

use crate::store::ThumbSize;

#[derive(Debug, Default, Clone)]
pub struct Meta {
    /// Wall-clock time as if UTC (see db.rs).
    pub taken_at: Option<i64>,
    pub taken_src: Option<&'static str>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u32>,
    pub duration: Option<f64>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

pub fn media_of(mime: &str) -> &'static str {
    if mime.starts_with("image/") {
        "photo"
    } else if mime.starts_with("video/") {
        "video"
    } else {
        "file"
    }
}

pub fn guess_mime(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    // mime_guess gaps that matter for phones.
    if lower.ends_with(".heic") || lower.ends_with(".heif") {
        return "image/heic".into();
    }
    if lower.ends_with(".dng") {
        return "image/x-adobe-dng".into();
    }
    mime_guess::from_path(filename)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

/// Where did this photo come from? Decided from the path on the device plus
/// whether EXIF says a camera took it. Stored at ingest because the path is
/// gone afterwards.
pub fn classify_source(
    source_path: Option<&str>,
    filename: &str,
    has_camera: bool,
) -> &'static str {
    let p = format!("{}/{}", source_path.unwrap_or(""), filename).to_lowercase();
    let has = |s: &str| p.contains(s);
    if has("screenshot") || has("screen shot") || has("screen_recording") || has("screenrecord") {
        "screenshot"
    } else if has("whatsapp")
        || has("telegram")
        || has("signal")
        || has("messenger")
        || has("instagram")
    {
        "messaging"
    } else if has("scan") {
        "scan"
    } else if has("-edited") || has("_edited") || has("/edited") || has("snapseed") {
        "edited"
    } else if has("/dcim/") || has("dcim/camera") || has("dcim/100apple") || has_camera {
        "camera"
    } else if has("download") {
        "download"
    } else {
        "other"
    }
}

/// Dates embedded in common phone filenames:
/// `IMG_20230514_123456`, `PXL_20230514_123456789`, `VID-20230514-WA0003`,
/// `Screenshot_2023-05-14-12-34-56`, `Screenshot 2023-05-14 at 12.34.56`,
/// `20230514_123456`, `signal-2023-05-14-123456`.
pub fn date_from_filename(name: &str) -> Option<i64> {
    // Scan for YYYY[-_.]?MM[-_.]?DD then optional separator + HH MM SS.
    let bytes: Vec<char> = name.chars().collect();
    let n = bytes.len();
    let mut i = 0;
    while i + 8 <= n {
        if let Some((date, j)) = parse_date_at(&bytes, i) {
            // Optional time after up to 4 separator chars (" at ", "_", "-").
            let mut k = j;
            while k < n && !bytes[k].is_ascii_digit() && k - j <= 4 {
                k += 1;
            }
            let time = parse_time_at(&bytes, k)
                .map(|(t, _)| t)
                .unwrap_or((12, 0, 0));
            let dt = date.and_hms_opt(time.0, time.1, time.2)?;
            return Some(dt.and_utc().timestamp());
        }
        i += 1;
    }
    None
}

fn num(b: &[char], at: usize, len: usize) -> Option<u32> {
    if at + len > b.len() {
        return None;
    }
    let s: String = b[at..at + len].iter().collect();
    if !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_date_at(b: &[char], i: usize) -> Option<(NaiveDate, usize)> {
    // Must not be in the middle of a longer number.
    if i > 0 && b[i - 1].is_ascii_digit() {
        return None;
    }
    let y = num(b, i, 4)?;
    if !(1990..=2100).contains(&y) {
        return None;
    }
    let mut j = i + 4;
    let sep = |j: usize| j < b.len() && matches!(b[j], '-' | '_' | '.');
    if sep(j) {
        j += 1;
    }
    let m = num(b, j, 2)?;
    j += 2;
    if sep(j) {
        j += 1;
    }
    let d = num(b, j, 2)?;
    j += 2;
    Some((NaiveDate::from_ymd_opt(y as i32, m, d)?, j))
}

fn parse_time_at(b: &[char], i: usize) -> Option<((u32, u32, u32), usize)> {
    let h = num(b, i, 2)?;
    let mut j = i + 2;
    let sep = |j: usize| j < b.len() && matches!(b[j], '-' | '_' | '.' | ':');
    if sep(j) {
        j += 1;
    }
    let m = num(b, j, 2)?;
    j += 2;
    if sep(j) {
        j += 1;
    }
    let s = num(b, j, 2)?;
    j += 2;
    if h > 23 || m > 59 || s > 60 {
        return None;
    }
    Some(((h, m, s.min(59)), j))
}

/// Pull metadata out of a stored file. Never fails: unknown → empty fields.
pub fn extract(path: &Path, mime: &str) -> Meta {
    let mut meta = Meta::default();
    if mime.starts_with("image/") {
        read_exif(path, &mut meta);
        // Real pixel size from the header (EXIF PixelX/YDimension goes stale
        // after crops/edits). Blobs have no extension, so sniff the format.
        let dims = image::ImageReader::open(path)
            .and_then(|r| r.with_guessed_format())
            .ok()
            .and_then(|r| r.into_dimensions().ok());
        if let Some((w, h)) = dims {
            meta.width = Some(w);
            meta.height = Some(h);
        }
        // EXIF orientation 5–8 means the stored pixels are rotated 90°.
        if matches!(meta.orientation, Some(5..=8)) {
            std::mem::swap(&mut meta.width, &mut meta.height);
        }
    } else if mime.starts_with("video/") {
        probe_video(path, &mut meta);
    }
    meta
}

fn read_exif(path: &Path, meta: &mut Meta) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    let Ok(ex) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else {
        return;
    };
    use exif::{In, Tag, Value};

    let ascii = |tag: Tag| -> Option<String> {
        let f = ex.get_field(tag, In::PRIMARY)?;
        match &f.value {
            Value::Ascii(v) if !v.is_empty() => {
                let s = String::from_utf8_lossy(&v[0])
                    .trim()
                    .trim_end_matches('\0')
                    .to_string();
                (!s.is_empty()).then_some(s)
            }
            _ => None,
        }
    };
    let uint = |tag: Tag| {
        ex.get_field(tag, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
    };

    for tag in [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(s) = ascii(tag) {
            if let Ok(dt) = NaiveDateTime::parse_from_str(&s, "%Y:%m:%d %H:%M:%S") {
                meta.taken_at = Some(dt.and_utc().timestamp());
                meta.taken_src = Some("exif");
                break;
            }
        }
    }
    meta.make = ascii(Tag::Make);
    meta.model = ascii(Tag::Model);
    meta.orientation = uint(Tag::Orientation);
    meta.width = uint(Tag::PixelXDimension);
    meta.height = uint(Tag::PixelYDimension);

    let coord = |tag: Tag, rf: Tag, neg: u8| -> Option<f64> {
        let f = ex.get_field(tag, In::PRIMARY)?;
        let Value::Rational(v) = &f.value else {
            return None;
        };
        if v.len() < 3 {
            return None;
        }
        let deg = v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0;
        let sign = match ex.get_field(rf, In::PRIMARY).map(|f| &f.value) {
            Some(Value::Ascii(r)) if r.first().and_then(|s| s.first()) == Some(&neg) => -1.0,
            _ => 1.0,
        };
        deg.is_finite().then_some(sign * deg)
    };
    meta.lat = coord(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S');
    meta.lon = coord(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W');
    // (0,0) is "no fix" on many phones.
    if meta
        .lat
        .zip(meta.lon)
        .is_some_and(|(a, b)| a.abs() < 1e-6 && b.abs() < 1e-6)
    {
        meta.lat = None;
        meta.lon = None;
    }
}

fn probe_video(path: &Path, meta: &mut Meta) {
    let Ok(out) = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .arg("stream=width,height:stream_side_data=rotation:format=duration:format_tags=creation_time,location,com.apple.quicktime.location.ISO6709")
        .args(["-of", "json"])
        .arg(path)
        .output()
    else {
        return;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return;
    };
    if let Some(s) = v["streams"].get(0) {
        meta.width = s["width"].as_u64().map(|x| x as u32);
        meta.height = s["height"].as_u64().map(|x| x as u32);
        let rot = s["side_data_list"]
            .as_array()
            .and_then(|l| l.iter().find_map(|d| d["rotation"].as_i64()))
            .unwrap_or(0);
        if rot.abs() == 90 || rot.abs() == 270 {
            std::mem::swap(&mut meta.width, &mut meta.height);
        }
    }
    let fmt = &v["format"];
    meta.duration = fmt["duration"].as_str().and_then(|s| s.parse().ok());
    if let Some(ct) = fmt["tags"]["creation_time"].as_str() {
        // UTC instant; videos rarely carry a zone. Good enough as wall clock.
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ct) {
            if dt.timestamp() > 0 {
                meta.taken_at = Some(dt.timestamp());
                meta.taken_src = Some("video");
            }
        }
    }
    let loc = fmt["tags"]["location"]
        .as_str()
        .or(fmt["tags"]["com.apple.quicktime.location.ISO6709"].as_str());
    if let Some((la, lo)) = loc.and_then(parse_iso6709) {
        meta.lat = Some(la);
        meta.lon = Some(lo);
    }
}

/// `+12.3456+078.9012/` or `+12.3456+078.9012+100.0/`
fn parse_iso6709(s: &str) -> Option<(f64, f64)> {
    let s = s.trim_end_matches('/');
    let idx: Vec<usize> = s
        .char_indices()
        .filter(|(i, c)| *i > 0 && (*c == '+' || *c == '-'))
        .map(|(i, _)| i)
        .collect();
    let lat: f64 = s.get(..*idx.first()?)?.parse().ok()?;
    let lon_end = idx.get(1).copied().unwrap_or(s.len());
    let lon: f64 = s.get(idx[0]..lon_end)?.parse().ok()?;
    Some((lat, lon))
}

/// Render a JPEG thumbnail. Uses the `image` crate for common stills and falls
/// back to ffmpeg (videos, HEIC, anything else ffmpeg can decode).
pub fn make_thumb(
    src: &Path,
    mime: &str,
    orientation: Option<u32>,
    size: ThumbSize,
    dst: &Path,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst.parent().unwrap())?;
    // Unique temp name: the worker and an on-demand request may render the
    // same thumbnail at once; each writes its own file and renames atomically.
    let tmp = dst.with_extension(format!("{}.part", uuid::Uuid::new_v4().simple()));
    let res = if mime.starts_with("image/") && mime != "image/heic" {
        thumb_image(src, orientation, size, &tmp).or_else(|e| {
            tracing::debug!("image decode failed ({e:#}), trying ffmpeg");
            thumb_ffmpeg(src, false, size, &tmp)
        })
    } else if mime.starts_with("video/") || mime.starts_with("image/") {
        thumb_ffmpeg(src, mime.starts_with("video/"), size, &tmp)
    } else {
        bail!("no thumbnail for {mime}")
    };
    match res {
        Ok(()) => {
            std::fs::rename(&tmp, dst)?;
            Ok(())
        }
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            Err(e)
        }
    }
}

fn thumb_image(
    src: &Path,
    orientation: Option<u32>,
    size: ThumbSize,
    dst: &Path,
) -> anyhow::Result<()> {
    let img = image::ImageReader::open(src)?
        .with_guessed_format()?
        .decode()
        .context("decode")?;
    let mut img = img.thumbnail(size.max_edge(), size.max_edge());
    if let Some(o) = orientation.and_then(|o| image::metadata::Orientation::from_exif(o as u8)) {
        img.apply_orientation(o);
    }
    let rgb = img.to_rgb8();
    let out = std::io::BufWriter::new(std::fs::File::create(dst)?);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(
        out,
        if size == ThumbSize::Sm { 78 } else { 85 },
    );
    enc.encode_image(&rgb)?;
    Ok(())
}

fn thumb_ffmpeg(src: &Path, video: bool, size: ThumbSize, dst: &Path) -> anyhow::Result<()> {
    let m = size.max_edge();
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if video {
        cmd.args(["-ss", "0.5"]);
    }
    cmd.arg("-i").arg(src);
    cmd.args([
        "-frames:v",
        "1",
        "-vf",
        &format!("scale='if(gt(iw,ih),min({m},iw),-2)':'if(gt(iw,ih),-2,min({m},ih))'"),
        "-q:v",
        "4",
        "-f",
        "image2",
        "-c:v",
        "mjpeg",
    ]);
    cmd.arg(dst);
    let out = cmd.output().context("run ffmpeg (is it installed?)")?;
    if !out.status.success() || !dst.exists() {
        // Very short videos: retry from the first frame.
        if video {
            let out2 = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
                .arg(src)
                .args([
                    "-frames:v",
                    "1",
                    "-vf",
                    &format!("scale={m}:-2"),
                    "-f",
                    "image2",
                    "-c:v",
                    "mjpeg",
                ])
                .arg(dst)
                .output()?;
            if out2.status.success() && dst.exists() {
                return Ok(());
            }
        }
        bail!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd(ts: i64) -> String {
        chrono::DateTime::from_timestamp(ts, 0)
            .unwrap()
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    }

    #[test]
    fn filename_dates() {
        assert_eq!(
            ymd(date_from_filename("IMG_20230514_123456.jpg").unwrap()),
            "2023-05-14 12:34:56"
        );
        assert_eq!(
            ymd(date_from_filename("PXL_20230514_123456789.jpg").unwrap()),
            "2023-05-14 12:34:56"
        );
        assert_eq!(
            ymd(date_from_filename("Screenshot_2023-05-14-12-34-56-123_com.app.png").unwrap()),
            "2023-05-14 12:34:56"
        );
        assert_eq!(
            ymd(date_from_filename("Screenshot 2023-05-14 at 12.34.56.png").unwrap()),
            "2023-05-14 12:34:56"
        );
        assert_eq!(
            ymd(date_from_filename("IMG-20230514-WA0003.jpg").unwrap()),
            "2023-05-14 12:00:00"
        );
        assert!(date_from_filename("DSC01234.JPG").is_none());
        assert!(date_from_filename("holiday.jpg").is_none());
    }

    #[test]
    fn sources() {
        assert_eq!(
            classify_source(Some("/sdcard/DCIM/Camera"), "IMG_1.jpg", false),
            "camera"
        );
        assert_eq!(
            classify_source(Some("/sdcard/Pictures/Screenshots"), "a.png", false),
            "screenshot"
        );
        assert_eq!(
            classify_source(Some("/sdcard/Download"), "a.jpg", false),
            "download"
        );
        assert_eq!(
            classify_source(
                Some("/sdcard/Android/media/com.whatsapp/WhatsApp/Media"),
                "a.jpg",
                false
            ),
            "messaging"
        );
        assert_eq!(classify_source(None, "random.jpg", true), "camera");
        assert_eq!(classify_source(None, "random.jpg", false), "other");
    }

    #[test]
    fn iso6709() {
        assert_eq!(parse_iso6709("+28.6139+077.2090/"), Some((28.6139, 77.209)));
        assert_eq!(
            parse_iso6709("-33.8688+151.2093+012.000/"),
            Some((-33.8688, 151.2093))
        );
    }
}
