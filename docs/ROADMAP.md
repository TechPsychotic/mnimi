# mními — roadmap

**Aim:** a LAN-first, self-hosted replacement for Google Drive + Google Photos
(+ OneDrive). A Raspberry Pi 4 (or any old machine) with USB-SATA disks is the
central server; phones and laptops auto-back-up docs and photos whenever they
are on the home Wi-Fi. Data never leaves the house. Existing Google Drive /
Photos content is migrated in via Google Takeout, and from then on mními is used
instead of Drive/Photos.

Repo dir and crate/package names are ASCII (`mnimi`, `mnimi-*`); "mními" (μ
logo) is display text only — accented paths break cargo/npm/Docker/cross tools.

---

## Architecture (decided — hard to change later)

```
 phone (Flutter app) ──┐  auto-backup on home Wi-Fi (mDNS _mnimi._tcp)
 laptop (sync agent) ──┼──► mnimi server (Rust/axum, Pi 4, aarch64) ──► USB-SATA disk(s)
 browser (web UI) ─────┘        │  SQLite (+FTS5, +vectors) on the HDD, not the SD card
                                └─ job queue ◄── ML worker (on-Pi, or laptop/GPU drains it remotely)
```

1. **Content-addressed store.** Every original is hashed with BLAKE3 and stored
   once at `objects/ab/cd/<hash>` — immutable, deduplicated across users and
   devices. Thumbnails/previews are a separate, disposable cache
   (`cache/thumb/<hash>.webp`). A "file" or "photo" is a DB row pointing at a
   blob, so renames/moves/albums never touch the disk.
2. **Provenance on every upload, from day one.** `device_id`, original path on
   the device, original mtime, uploader. Photo *kind* (camera / screenshot /
   download / messaging / edited / scan) is derived from the source path
   (`DCIM/Camera`, `Pictures/Screenshots`, `Download`, `WhatsApp/Media` …) plus
   EXIF camera tags. Without the path stored, the kind can't be recovered later.
3. **Hybrid search, not "everything in vector space".** Structured facets —
   date, place, size, kind, device, album, person, frequency (views) — are
   plain SQLite columns/indexes; filenames + captions + OCR text in FTS5.
   Vectors only where they win: semantic photo search (CLIP/SigLIP text→image)
   and faces (ArcFace embeddings → People clusters). Brute-force cosine or
   `sqlite-vec` is fine on a Pi at ~100k photos; no Qdrant/Milvus.
   The "soft links" idea is implemented as virtual collections: every view
   (album, person, place, device, kind, "Screenshots from 2023") is a query,
   not a copy.
4. **Multi-user + privacy from the start.** argon2id passwords, opaque session
   tokens. Every asset has an owner and is visible only to them. **Shared
   albums** are a separate ACL (album ↔ member, role viewer/contributor) and
   are the only way another user sees your photos. A household-wide "Shared"
   space is just an album/folder whose ACL is everyone.
5. **ML is a job queue.** Ingest enqueues `thumb`, `exif`, `clip`, `faces`,
   `ocr` jobs. The Pi runs a slow local worker (CLIP/face on a Pi 4 CPU is ~1–2
   s per image); a laptop/desktop can run `mnimi worker --server http://pi:7070`
   to drain the backlog fast over the same API. Models via ONNX Runtime
   (`ort` crate): SCRFD (face detect), ArcFace/MobileFaceNet (face embed),
   SigLIP/CLIP-small (semantic), PP-OCR or Tesseract (screenshots).
6. **One binary, cross-compiled.** `mnimi serve` on the Pi, built with
   `cargo-zigbuild` / `cross` for `aarch64-unknown-linux-gnu`. Pure-Rust deps
   where possible (rusqlite `bundled`, `image`, `kamadak-exif`). ffmpeg is a
   runtime dependency for video thumbnails (apt-installable on Pi OS).

---

## Phases

### P0 — Foundation — done 2026-12-01
- [x] Repo, roadmap, workspace (`crates/mnimi-server`, `web/`)
- [x] SQLite schema: users, sessions, devices, blobs, assets (photos+files),
      albums, album_members, album_assets, jobs
- [x] Auth: first-run admin bootstrap, login/logout, argon2id, bearer/cookie
      sessions
- [x] Upload API (multipart, streamed to temp → BLAKE3 → atomic move into the
      CAS), dedup on hash, provenance fields (device, source path, mtime)
- [x] EXIF extraction (taken-at, camera make/model, GPS, dimensions,
      orientation) with `kamadak-exif`; kind classifier from path + EXIF
- [x] Thumbnails (`image` crate, EXIF-orientation aware, WebP/JPEG); ffmpeg
      frame grab for video
- [x] Timeline API (owner-scoped, grouped by day), asset/thumb/original
      download, Files API (folder tree view of documents)
- [x] Server-side import of a local folder (`mnimi import <dir> --user`) —
      the first migration path
- [x] Web UI: liquid-glass theme, metallic μ logo, **desktop** = free-floating
      movable/resizable window manager (Photos, Files, Albums, Upload, Settings),
      **phone** = full-screen gallery with bottom tab bar
- [x] Pi packaging: `deploy/build-pi.sh` (cargo-zigbuild / cross), `install.sh`,
      hardened systemd unit — *scripted, not yet run on real Pi hardware*
- [x] Embed `web/dist` into the binary (`--features embed-web`; the Pi build
      uses it — single-file deploy)
- [ ] Virtualised timeline (only render visible rows) for 100k+ libraries
- [x] Integration tests for the HTTP API (setup/auth, privacy until shared,
      unsharing, owner-only edits, dedup, path normalisation, trash)

### P1 — Migration off Google — done 2026-12-01
- [x] **Google Takeout importer** (`mnimi import-takeout`, and Settings →
      Import in the web UI). Reads extracted folders **or the takeout-*.zip
      parts in place** (two passes: index every JSON sidecar across all parts,
      then stream media — a sidecar may live in another part). Sidecar matching
      covers `.json` / `.supplemental-metadata.json` (and truncated forms), the
      `(n)` duplicate counter moving after the extension, `-edited` copies,
      dropped extensions, title fallback and live-photo videos; unmatched files
      are reported, not guessed.
- [x] Metadata: EXIF date wins, else `photoTakenTime` converted to wall clock
      (`--tz`, default server zone); GPS (0,0 = none), favourites, captions and
      people (searchable), original device folder → screenshot/WhatsApp/camera
      kinds; trashed items skipped. Albums (not "Photos from YYYY") with
      `metadata.json` titles/descriptions; Drive → Files under `/Drive/…`.
- [x] Resumable/idempotent (content hashing; album links and metadata only
      fill gaps); per-user drop folder `<data>/import/<user>/`; JSON report in
      `<data>/import/reports/`; progress in the UI.
- [x] **Batch imports in any order** (v4 tables `takeout_sidecars`,
      `takeout_pending`, `takeout_albums`): an export bigger than the disk can
      hold twice is imported a few parts at a time, deleting parts in between.
      Sidecars seen earlier match later media; media imported before its
      sidecar is fixed up (date, GPS, people, origin → screenshot etc., Google
      bin → mními trash) when it arrives; albums named after their folder get
      the real title from a late `metadata.json`. Tested: A→B and B→A end
      identical to one run over A+B.
- [x] Schema migrations (`PRAGMA user_version`; v2 = captions, people, FTS;
      v3 = upload sessions; v4 = Takeout memory).
- [ ] Verified only against synthetic fixtures so far — run on a real export
      and extend the matcher with anything it reports as unmatched.

### P2 — Auto-backup clients (server side done 2026-12-01)
- [ ] **Android/iOS app (Flutter)** — `mnimi-photos`: gallery UI + background
      backup. Home-network detection via mDNS (`_mnimi._tcp`) + optional SSID
      allow-list; only backs up on Wi-Fi (+ optionally charging). Chunked,
      resumable uploads; checks hash first (`HEAD /api/blobs/:hash`) to skip
      already-stored files. Android WorkManager; iOS BGProcessingTask
      (iOS limits background time — best effort + backup on app open).
- [ ] Desktop sync agent (`mnimi sync`): watch folders (Documents, Pictures)
      two-way, conflict copies, selective sync
- [x] Resumable chunked upload protocol server side (`/api/uploads`: create
      with optional BLAKE3 hash → dedup shortcut; PUT chunks at offsets, 409 +
      resume point when out of sync; complete verifies the hash; sessions in
      SQLite + parts on disk survive restarts; swept after 7 days)
- [x] mDNS advertisement `_mnimi._tcp.local.` (TXT: id, version, api, path)
      with a stable server id (`/api/status` → `server_id`); `--no-mdns`

### P3 — Photos intelligence
- [ ] Job worker + remote worker mode
- [ ] Faces: detect → embed → incremental clustering → "People"; name, merge,
      split, hide; cover face
- [ ] Semantic search ("dog on beach", "receipt") via CLIP/SigLIP text encoder
- [ ] OCR on screenshots/documents → FTS
- [ ] Places: reverse-geocode GPS offline (GeoNames cities dump) → place facets
      + map view
- [ ] Near-duplicate / burst detection (perceptual hash), "free up space"
- [ ] Memories: "On this day", trips (time+place clustering)
- [ ] Frequency: view counts / favourites feed ranking

### P4 — Drive features
- [ ] Folders, move/rename, trash (30 days), file versions
- [ ] Previews: PDF, office (via LibreOffice headless, optional), text, video
      streaming with range requests + HLS transcode for large files
- [ ] Share links (expiring, LAN-only by default)
- [ ] WebDAV endpoint (mount in Finder/Explorer/Files, use with any app)
- [ ] Storage quotas per user

### P5 — Reliability & ops (a single USB disk is a single point of failure)
- [ ] Mirror to a second disk (or scheduled `restic`/snapshot to it)
- [ ] SMART monitoring + disk health in Settings; low-space alerts
- [ ] Integrity scrub: re-hash blobs periodically, report bit-rot
- [ ] DB on the data disk (never the SD card); WAL + periodic `VACUUM INTO`
      backups
- [ ] Powered USB hub; note UAS quirks (`usb-storage.quirks=` if a bridge
      misbehaves)
- [ ] First-run hardening: whoever opens `/setup` first becomes admin — have
      `install.sh` create the admin via `mnimi user add --admin`, or accept
      setup only from localhost
- [ ] Remote access off-LAN via Tailscale (no port forwarding)
- [ ] HTTPS on LAN (local CA or Tailscale certs) so the PWA/camera APIs work

### P6 — Polish
- [x] Liquid glass: real refraction (ported from liquid-glass-react), ring
      mode for windows, sliding selection lenses, royal-blue/emerald palette,
      shadergradient wallpaper, italic platinum μ (2026-12-01)
- [ ] Light theme; saved window layouts (positions already persist)
- [ ] Safari/Firefox: displacement unsupported → currently clear glass + rim;
      consider a WebGL glass fallback
- [ ] HEIC support (needs libheif — check it cross-compiles to aarch64 before
      promising; fallback: ffmpeg decode)
- [ ] RAW previews, Live Photos / motion photos
- [ ] PWA install, offline cache of thumbnails
- [ ] i18n

---

## Improvements beyond the brief
- **Dedup across the household** for free (CAS), so the same WhatsApp forward
  on three phones costs one copy.
- **Hash-first uploads** — phones never re-send what the server has.
- **Remote ML worker** — heavy models run on the laptop when it's home; the Pi
  stays responsive.
- **Bit-rot scrub + mirror** — Google gave you redundancy; a lone USB disk
  doesn't. This is the difference between a toy and a Drive replacement.
- **Everything is a query** (soft links) — albums, people, places, kinds,
  devices are views over one asset table; no copies, instant re-organisation.
- **Offline reverse geocoding** — places without sending GPS to any API.

## Open questions
- Which phones (Android only, or iOS too)? Affects how good background backup can be.
- How many users in the house, and should there be one household "Family" library?
- Disk layout: one big disk, or two for mirroring from the start?
