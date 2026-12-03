#!/usr/bin/env bash
# Format a USB disk as ext4 for mními and mount it at /mnt/mnimi (via fstab).
#
#   sudo ./prepare-disk.sh            # lists USB disks
#   sudo ./prepare-disk.sh /dev/sda   # shows what's on it, asks, then ERASES it
#
# Refuses the disk holding / and anything that isn't on USB. Shows the
# current contents (mounted read-only) and asks you to type "erase" first.
set -euo pipefail
MNT="${MNT:-/mnt/mnimi}"
LABEL="${LABEL:-mnimi}"
[[ $EUID -eq 0 ]] || { echo "run with sudo"; exit 1; }

if [[ $# -lt 1 ]]; then
  echo "USB disks:"; lsblk -d -o NAME,SIZE,MODEL,TRAN | awk 'NR==1 || /usb/'
  echo "usage: sudo $0 /dev/sdX"; exit 1
fi
DEV="$1"
[[ -b "$DEV" && "$(lsblk -dno TYPE "$DEV")" == disk ]] || { echo "$DEV is not a whole disk"; exit 1; }
[[ "$(lsblk -dno TRAN "$DEV")" == usb ]] || { echo "$DEV is not a USB disk; refusing"; exit 1; }
ROOT_DISK="/dev/$(lsblk -no PKNAME "$(findmnt -no SOURCE /)")"
[[ "$DEV" != "$ROOT_DISK" ]] || { echo "$DEV holds the root filesystem; refusing"; exit 1; }

echo "== $DEV: $(lsblk -dno SIZE,MODEL "$DEV")"
lsblk -o NAME,SIZE,FSTYPE,LABEL,MOUNTPOINTS "$DEV"

PEEK=$(mktemp -d)
for p in $(lsblk -lnpo NAME,TYPE "$DEV" | awk '$2=="part"{print $1}'); do
  if findmnt -S "$p" >/dev/null; then echo "$p is mounted; unmount it first"; exit 1; fi
  if mount -o ro "$p" "$PEEK" 2>/dev/null; then
    echo "-- $p contents ($(df -h --output=used "$PEEK" | tail -1 | tr -d ' ') used):"
    (cd "$PEEK" && find . -mindepth 1 -maxdepth 2 \
      -not -path './System Volume Information*' -not -path './$RECYCLE.BIN*' -not -path './lost+found' \
      | head -40)
    umount "$PEEK"
  else
    echo "-- $p: could not mount to inspect"
  fi
done
rmdir "$PEEK"

echo
read -r -p "ERASE everything on $DEV and format it ext4? Type 'erase' to continue: " ok
[[ "$ok" == erase ]] || { echo "aborted, nothing changed"; exit 1; }

wipefs -a "$DEV" >/dev/null
printf 'label: gpt\n,,L\n' | sfdisk -q "$DEV"
udevadm settle
PART=$(lsblk -lnpo NAME,TYPE "$DEV" | awk '$2=="part"{print $1; exit}')
mkfs.ext4 -q -F -L "$LABEL" -m 1 "$PART"
UUID=$(blkid -s UUID -o value "$PART")

install -d "$MNT"
sed -i "\#[[:space:]]$MNT[[:space:]]#d" /etc/fstab
# nofail: the Pi still boots without the disk; mnimi.service has
# RequiresMountsFor so it won't run against the empty mountpoint.
echo "UUID=$UUID $MNT ext4 defaults,noatime,nofail,x-systemd.device-timeout=30s 0 2" >> /etc/fstab
systemctl daemon-reload
mount "$MNT"
echo "→ $PART (ext4, UUID $UUID) mounted at $MNT"; df -h "$MNT"
