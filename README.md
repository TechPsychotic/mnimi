<p align="center"><img src="web/public/mu.svg" width="96" alt="mními"></p>

<h1 align="center">mními</h1>
<p align="center"><i>Your photos and files, on your own network.</i></p>

mními (μνήμη, "memory") is a self-hosted, LAN-first replacement for Google
Drive and Google Photos. A Raspberry Pi 4 with USB-SATA disks, or any old
machine, holds everything. Phones and laptops back up to it at home, and nothing
leaves the house.

- **Photos**: a justified timeline grouped by day, with EXIF dates, camera and
  GPS. Each photo's source is detected automatically (camera, screenshot,
  download or messaging), and you can filter by year or device, search, keep
  favourites, and open a viewer with full details.
- **Files**: a Drive-style folder tree with drag-and-drop upload, downloads and
  trash.
- **Albums**: private by default. A **shared** album is visible to everyone in
  the house, and each person's own backup stays private to them.
- **Dedup**: every original is stored once, keyed by its BLAKE3 hash.
  Re-uploads and the same photo backed up from several phones cost no extra
  space.
- **Two interfaces from one web app**: on a laptop it's a liquid-glass desktop
  with movable, resizable windows and a dock. On a phone it's a full-screen
  gallery with a floating tab bar. The glass really refracts what passes beneath
  it, and selection lenses spring between items (see docs/BRAND.md).

See **[docs/ROADMAP.md](docs/ROADMAP.md)** for the architecture and the plan:
Google Takeout migration, auto-backup apps for phones, face grouping into
People, semantic search, and disk mirroring.

## Run it (dev)

```sh
# web UI
cd web && npm install && npm run build && cd ..
# server (data dir holds originals, thumbnails and mnimi.db)
cargo run -- --data ./mnimi-data serve --addr 0.0.0.0:7070
# single binary with the UI baked in (what the Pi build ships):
cargo build --release --features embed-web
# → http://localhost:7070, where the first visit creates the admin account
```

For hot reload on the UI, keep the server running and use `cd web && npm run dev`
(it serves on :5173 and proxies `/api` to :7070).

## CLI

```sh
mnimi serve [--addr 0.0.0.0:7070] [--web web/dist] [--no-mdns]   # advertises _mnimi._tcp on the LAN
mnimi user add <username> --password … [--name "Display Name"] [--admin]
mnimi user list
mnimi import <dir> --user <username> [--device "Old phone"] [--folder /Docs] [--media-in-files]
mnimi import-takeout takeout-*.zip --user <username> [--tz +05:30]   # Google Photos + Drive
```

**Moving off Google:** export Google Photos (and Drive) at takeout.google.com as
.zip, copy the zips (no need to unzip) into `<data>/import/<username>/` on the
server, then Settings → Import in the web UI (or run `import-takeout`). Dates,
GPS, captions, favourites, people and albums come along; re-running is safe.
Export too big to keep on disk next to your library? Import a few zips at a
time and delete them as you go; a photo's metadata can arrive in a later batch.

`--data` (or `MNIMI_DATA`) chooses the data directory for every command.
`import` is idempotent, so re-running it only adds new files.

## Raspberry Pi 4

```sh
deploy/build-pi.sh                       # needs cargo-zigbuild + zig, or CROSS=1 with cross
scp dist/mnimi-aarch64.tar.gz pi@raspberrypi.local:
ssh pi@raspberrypi.local 'tar xzf mnimi-aarch64.tar.gz'
ssh -t pi@raspberrypi.local 'sudo ~/mnimi/setup-pi.sh /dev/sda'
```

`setup-pi.sh` shows what's on the USB disk, and only after you type `erase`
formats it ext4 and mounts it at `/mnt/mnimi` (fstab, `nofail`). It then
installs the service and creates your Takeout drop folder. The database and
originals never live on the SD card. Use a powered USB hub for 3.5" drives.
Tested on a Pi 4 (8 GB) running Ubuntu 26.10.

## Layout

```
crates/mnimi-server   Rust: axum API, SQLite (rusqlite, FTS5), CAS store, EXIF, thumbnails, job worker
web/                  React 19 + Vite + zustand + react-rnd; liquid glass in web/src/glass,
                      shadergradient wallpaper, paper-design LiquidMetal hero
deploy/               Pi build script, installer, systemd unit
docs/ROADMAP.md       architecture decisions + phased plan
```

### Data directory

```
objects/ab/cd/<blake3>        originals (read-only, deduplicated)
cache/thumb/ab/<hash>-sm.jpg  thumbnails (safe to delete; regenerated on demand)
mnimi.db                      SQLite (WAL)
```

### API (all under `/api`, auth via the `mnimi_session` cookie or `Authorization: Bearer`)

| | |
|---|---|
| `GET /status` · `POST /setup` · `POST /auth/login` · `POST /auth/logout` | bootstrap, sessions |
| `POST /devices` | register a backup client and get a `device_id` |
| `POST /upload` (multipart) | fields `device_id`, `source_path`, `mtime` (ms), `tz_offset` (min), `folder`, then `file`; text fields apply to the files after them |
| `POST /assets/check {hashes}` | which BLAKE3 hashes you already have, so clients can skip them |
| `POST /uploads` · `PUT /uploads/:id?offset=N` · `GET /uploads/:id` · `POST /uploads/:id/complete` · `DELETE /uploads/:id` | resumable chunked upload for backup clients (send the BLAKE3 `hash` to skip what the server already has) |
| `GET /imports` · `POST /imports/takeout {names, tz}` | Google Takeout import from your drop folder |
| `GET /timeline?media&source&device&year&favorite&q&before&limit` | your photos and videos, newest first, cursor-paginated |
| `GET /facets` · `GET /stats` | filter counts, storage |
| `GET/PATCH/DELETE /assets/:id` · `/thumb?size=sm\|lg` · `/original` (Range) | asset access |
| `GET /files?folder=` · `POST /folders` | Drive view |
| `GET/POST /albums` · `GET/PATCH/DELETE /albums/:id` · `POST/DELETE /albums/:id/assets` | albums and sharing |
