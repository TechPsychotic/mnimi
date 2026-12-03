#!/usr/bin/env bash
# First-time Pi setup, run from the unpacked release folder:
#   sudo ./setup-pi.sh /dev/sda
# 1. formats the USB disk as ext4 and mounts it at /mnt/mnimi (asks first)
# 2. installs mními as a systemd service with its data on that disk
# 3. makes /mnt/mnimi/import/<you>/ writable by you, for Takeout zips
set -euo pipefail
cd "$(dirname "$0")"
[[ $EUID -eq 0 ]] || { echo "run with sudo"; exit 1; }
DATA=/mnt/mnimi

if findmnt -n "$DATA" >/dev/null && [[ "$(findmnt -no FSTYPE "$DATA")" == ext4 ]]; then
  echo "$DATA already mounted (ext4); skipping disk setup"
else
  ./prepare-disk.sh "${1:?usage: sudo $0 /dev/sdX}"
fi

./install.sh "$DATA"

# Drop folder for the person who ran sudo (Takeout zips land here; the
# importer reads them in place). Group-writable so both they and the
# service can use it.
ME="${SUDO_USER:-}"
if [[ -n "$ME" && "$ME" != root ]]; then
  usermod -aG mnimi "$ME"
  install -d -o mnimi -g mnimi -m 2775 "$DATA/import" "$DATA/import/$ME"
  echo "Takeout drop folder: $DATA/import/$ME  (log out and back in for group access)"
fi
