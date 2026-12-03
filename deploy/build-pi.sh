#!/usr/bin/env bash
# Build mními for a Raspberry Pi 4 (64-bit Raspberry Pi OS, aarch64) as a
# single binary (web UI embedded) and pack it into dist/mnimi-aarch64.tar.gz.
#
# Needs one of:
#   cargo-zigbuild  (cargo install cargo-zigbuild; plus `zig` on PATH)  ← default
#   cross           (cargo install cross; needs Docker/Podman)          ← CROSS=1
# Or on the Pi itself (~20 min on a Pi 4):
#   (cd web && npm ci && npm run build) && cargo build --release --features embed-web
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET=aarch64-unknown-linux-gnu

(cd web && npm ci && npm run build)

rustup target add "$TARGET" >/dev/null
if [[ "${CROSS:-0}" == 1 ]]; then
  cross build --release --target "$TARGET" --features embed-web
else
  # Pin glibc 2.31 so the binary runs on Bullseye and Bookworm alike.
  cargo zigbuild --release --target "$TARGET.2.31" --features embed-web
fi

rm -rf dist/mnimi && mkdir -p dist/mnimi
cp "target/$TARGET/release/mnimi" dist/mnimi/
cp deploy/mnimi.service deploy/install.sh deploy/prepare-disk.sh deploy/setup-pi.sh dist/mnimi/
tar -C dist -czf dist/mnimi-aarch64.tar.gz mnimi
echo "→ dist/mnimi-aarch64.tar.gz  (scp to the Pi, untar, sudo ./install.sh)"
