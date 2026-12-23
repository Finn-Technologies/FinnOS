# Sent to the private live console by test_managed_vm.py.
set -Eeuo pipefail
trap 'echo "QA_FAILED_$LINENO"' ERR
grep -Fqw 'finn.test_disk=disposable' /proc/cmdline
test -d /sys/firmware/efi
test "$(cat /sys/block/vda/size)" = 54525952
test "$(cat /sys/block/vda/ro)" = 0
test ! -e /dev/vda1
test "$(cat /sys/block/vdb/ro)" = 1
media=/run/archiso/bootmnt
if ! mountpoint -q "$media"; then
    # Copy-to-RAM releases the ISO on guests with enough memory. Keep the
    # same device and label checks before allowing a disposable install.
    mountpoint -q /run/archiso/copytoram
    test "$(blkid -s LABEL -o value /dev/vdb1)" = FINNOS
    test "$(blkid -s TYPE -o value /dev/vdb1)" = iso9660
    mkdir -p "$media"
    mount -t iso9660 -o ro,nodev,nosuid,noexec /dev/vdb1 "$media"
fi
test "$(findmnt -no SOURCE -M "$media")" = /dev/vdb1
test -s "$media/finn/aarch64/airootfs.sfs"
signatures=$(wipefs --no-act --output TYPE --noheadings /dev/vda)
test -z "$signatures"

umask 077
mkdir /run/site
cd /run/site
echo QA_NEED_PASSWORD
IFS= read -rs password
printf '%s\n' "$password" >./admin
unset password
cat >newsroom.ini <<'PROFILE'
[desktop]
locale=de_DE.UTF-8
keyboard=de
browser=elaris.desktop
[settings]
reduced_motion=1
text_scale=1.1
[printers]
Editorial=ipps://print.example.test/ipp/print
[nfs Photos]
server=files.example.test
path=exports/photos
access=ro
[wifi]
ssid=School-Lab
PROFILE
python3 -I - <<'PY'
from pathlib import Path
import secrets
with Path("newsroom.ini").open("a") as config:
    config.write("psk=" + secrets.token_urlsafe(24) + "\n")
    config.write("[smb Layout]\nserver=files.example.test\npath=Layout\naccess=rw\nusername=site\n")
    config.write("password=" + secrets.token_urlsafe(24) + "\n")
    config.write("[smb News]\nserver=files.example.test\npath=News\naccess=rw\nusername=team\n")
    config.write("local_group=finn-share-news\npassword=" + secrets.token_urlsafe(24) + "\n")
PY

check_root() {
    local prefix=$1 path
    for path in . etc etc/pam.d etc/systemd/system root usr usr/local usr/local/bin \
                usr/local/libexec usr/local/libexec/finn-login-auth usr/local/libexec/finn-school \
                usr/local/libexec/finn-school/finn-directory.py \
                usr/local/libexec/finn-school/finn-login-directory.pam; do
        test "$(stat -c '%u:%g' "$prefix/$path")" = 0:0
        test -z "$(find "$prefix/$path" -maxdepth 0 -perm /022 -print)"
    done
}

check_root /run/archiso/airootfs
python3 -I /opt/finnos/vm/finn-provision.py check /run/site/newsroom.ini /run/site/admin \
    --image /run/archiso/airootfs --source /opt/finnos
echo QA_PREFLIGHT_OK
umask 022
layout=()
if [ "${1:-}" = ab ]; then layout+=(--ab-slots); fi
/usr/local/bin/finn-install --mode clean "${layout[@]}" --disk /dev/vda --yes --offline-only \
    --hostname desk-01 --timezone Europe/Berlin \
    --profile /run/site/newsroom.ini --admin-password-file /run/site/admin

target=/run/qa-target
mkdir "$target"
mount -o ro,noload /dev/vda3 "$target"
mount -o ro /dev/vda1 "$target/boot"
if [ "${1:-}" = ab ]; then
    test "$(blkid -s PARTLABEL -o value /dev/vda5)" = FINNOS_DATA
    test -x "$target/usr/local/bin/finn-update"
    for file in /opt/finnos/src/ota/finn-update /opt/finnos/src/ota/finn_ota/*.py; do
        cmp "$file" "$target/usr/local/bin/${file#/opt/finnos/src/ota/}"
    done
    test -L "$target/etc/systemd/system/finn-session.service.wants/finn-boot-health.service"
    test ! -L "$target/etc/systemd/system/graphical.target.wants/finn-boot-health.service"
    grep -Fxq '/data/home /home none bind,x-systemd.requires-mounts-for=/data 0 0' "$target/etc/fstab"
    test ! -e "$target/home/finn"
    mount -o ro,noload /dev/vda5 "$target/data"
    mount --bind "$target/data/home" "$target/home"
fi
check_root "$target"
ring=/etc/pacman.d/gnupg
test -s "$target$ring/pubring.gpg"
test -s "$target$ring/trustdb.gpg"
if [ "$(uname -m)" = aarch64 ]; then
    test -s "$target/usr/share/pacman/keyrings/archlinuxarm.gpg"
    test -s "$target/usr/share/pacman/keyrings/archlinuxarm-trusted"
fi
key=$(find "$target$ring/private-keys-v1.d" -type f -name '*.key' -size +0 -print -quit)
test -n "$key"
test ! -e "${key#"$target"}"
test ! -e "$target/etc/systemd/system/etc-pacman.d-gnupg.mount"
test -s "$target/boot/EFI/BOOT/BOOTAA64.EFI"
grep -q 'console=ttyAMA0,115200' "$target"/boot/loader/entries/*.conf
test "$(cat "$target/etc/hostname")" = desk-01
grep -Fxq 'LANG=de_DE.UTF-8' "$target/etc/locale.conf"
chroot "$target" locale -a | grep -Fxi 'de_DE.utf8'
grep -Fxq 'KEYMAP=de' "$target/etc/vconsole.conf"
grep -Fxq 'x-scheme-handler/https=elaris.desktop;' "$target/etc/xdg/mimeapps.list"
grep -Fxq 'Editorial=ipps://print.example.test/ipp/print' "$target/etc/finn/printers.conf"
grep -Fxq 'kb_layout=de' "$target/var/lib/finn/settings"
grep -Fxq 'reduced_motion=1' "$target/home/finn/.config/finn/settings"
test "$(stat -c '%u:%g:%a' "$target/etc/skel/.config/finn/settings")" = 0:0:600
printf '%s\n' reduced_motion=1 text_scale=1.1 kb_layout=de | cmp - "$target/etc/skel/.config/finn/settings"
test -L "$target/etc/systemd/system/graphical.target.wants/finn-greeter.service"
test -L "$target/etc/systemd/system/multi-user.target.wants/finn-setup-printers.service"
test ! -e "$target/etc/systemd/system/serial-getty@ttyAMA0.service.d/autologin.conf"
test ! -e "$target/etc/sudoers.d/finn-oobe"
test -s "$target/var/lib/finn/oobe_complete"
test "$(stat -c '%u:%g:%a' "$target/etc/NetworkManager/system-connections/finn-wifi.nmconnection")" = 0:0:600
test "$(stat -c '%u:%g:%a' "$target/etc/finn/smb/Layout.credentials")" = 0:0:600
test "$(stat -c '%u:%g:%a' "$target/etc/finn/smb/News.credentials")" = 0:0:600
test -x "$target/usr/bin/mount.cifs"
test -x "$target/usr/bin/mount.nfs"
grep -Eq '^//files\.example\.test/Layout /mnt/Layout cifs rw,noauto,.*seal,' "$target/etc/fstab"
grep -Eq '^//files\.example\.test/Layout .*file_mode=0600,dir_mode=0700 ' "$target/etc/fstab"
gid=$(awk -F: '$1=="finn-share-news" && $4=="" { print $3 }' "$target/etc/group")
test "$gid" -gt 0 && test "$gid" -lt 1000
grep -Eq "^//files\.example\.test/News /mnt/News cifs rw,noauto,.*seal,.*gid=$gid,.*file_mode=0660,dir_mode=0770 " "$target/etc/fstab"
grep -Eq '^files\.example\.test:/exports/photos /mnt/Photos nfs ro,noauto,.*vers=4,' "$target/etc/fstab"
awk '/password=|x-systemd\.automount/ {exit 1}' "$target/etc/fstab"
test "$(stat -c '%u:%g:%a' "$target/etc/NetworkManager/dispatcher.d/70-finn-shares")" = 0:0:755
test "$(stat -c '%u:%g:%a' "$target/etc/NetworkManager/dispatcher.d/70-finn-printers")" = 0:0:755
test "$(stat -c '%u:%g:%a' "$target/mnt/Photos")" = 0:0:700
test -z "$(find /run -maxdepth 1 -name 'finn-profile.*' -print)"
if [ "${1:-}" = ab ]; then
    umount "$target/home"
    umount "$target/data"
fi
umount "$target/boot"
umount "$target"
echo QA_INSTALLED
