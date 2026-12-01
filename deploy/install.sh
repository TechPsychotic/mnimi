#!/usr/bin/env bash
# Install mními on the Pi. Run from the unpacked release folder:
#   sudo ./install.sh [/mnt/mnimi]     # data dir — put it on the USB disk
set -euo pipefail
DATA="${1:-/mnt/mnimi}"
[[ $EUID -eq 0 ]] || { echo "run with sudo"; exit 1; }

if ! findmnt -T "$DATA" >/dev/null 2>&1 || [[ "$(findmnt -n -o TARGET -T "$DATA")" == "/" ]]; then
  echo "WARNING: $DATA is on the root filesystem (SD card?). Mount the data disk there first;"
  echo "         SQLite + originals on an SD card will wear it out. Continue anyway? [y/N]"
  read -r ok; [[ "$ok" == y ]] || exit 1
fi

apt-get install -y --no-install-recommends ffmpeg >/dev/null   # video thumbnails, HEIC fallback
id mnimi >/dev/null 2>&1 || useradd --system --home /opt/mnimi --shell /usr/sbin/nologin mnimi
install -d -o mnimi -g mnimi "$DATA"
install -d /opt/mnimi
install -m 755 mnimi /opt/mnimi/mnimi
rm -rf /opt/mnimi/web && cp -r web /opt/mnimi/web
sed "s#@DATA@#$DATA#" mnimi.service > /etc/systemd/system/mnimi.service
systemctl daemon-reload
systemctl enable --now mnimi
echo "mními is running → http://$(hostname -I | awk '{print $1}'):7070  (open it to create the admin account)"
