#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends qemu-system-x86
docker run --name finn-window -v "$RUNNER_TEMP/clients:/clients:ro" -v "$PWD:/src:ro" archlinux:base-devel bash -euc '
  pacman -Syu --noconfirm --needed git cmake ninja wayland wayland-protocols libxkbcommon freetype2 fontconfig libdrm libinput mesa seatd grim qt6-base qt6-wayland qt6-svg qt6-tools qt6-webengine libcups qpdf qt6-declarative layer-shell-qt xorg-xwayland ttf-dejavu ghostscript iproute2 python python-pillow curl dbus rust desktop-file-utils qt6-imageformats mkinitcpio kmod
  cp -a /src /tmp/finn
  cd /tmp/finn
  useradd -m builder
  chown -R builder:builder /tmp/finn
  runuser -u builder -- scripts/build-runtime-pkg.sh dist
  (cd dist && sha256sum -c *.pkg.tar.zst.sha256)
  pacman -U --noconfirm dist/finnos-runtime-*.pkg.tar.zst
  pacman -Qo /usr/local/bin/finn-open /usr/local/bin/finn-apklayer-setup /usr/local/bin/finn-comp
  test ! -e /usr/local/bin/finn-android
  printf "/usr/local/lib\n" >/etc/ld.so.conf.d/finn.conf
  ldconfig
  printf "y\n" | /usr/local/bin/finn-apklayer-setup --host
  useradd -m -g finn -G video finn
  mkdir /opt/clients
  cp /clients/*.apk /opt/clients/
  cp tests/apps-test.py /opt/
  cp tests/apklayer-window.sh /opt/
  install -m755 tests/apklayer-capture.sh /opt/apklayer-capture
  install -m755 tests/apklayer-init.sh /opt/apklayer-init
  cd /
  pacman -Sw --noconfirm linux
  systemd-machine-id-setup
  bsdtar -xf /var/cache/pacman/pkg/linux-[0-9]*-x86_64.pkg.tar.zst usr/lib/modules/
  k=$(basename "$(dirname "$(find /usr/lib/modules -name vmlinuz | head -1)")")
  depmod "$k"
  cp "/usr/lib/modules/$k/vmlinuz" /boot/linux
  echo "MODULES=(virtio_pci virtio_blk ext4)" >/tmp/test.conf
  echo "HOOKS=(base udev block filesystems)" >>/tmp/test.conf
  mkinitcpio -c /tmp/test.conf -k "$k" -g /boot/test.img
  rm -rf /tmp/finn /var/cache/pacman/pkg/*
  install -d -m700 -o finn /tmp/finn-runtime
  mkdir -p /opt/cache
  curl --fail -L https://github.com/erfanoabdi/apklayer/releases/download/v0.5.22/apklayer-runtime-x86_64-0.5.21.tar.zst -o /opt/cache/apklayer-runtime-x86_64-0.5.21.tar.zst
  # Precompute the JDK image natively. Android services require the guest display.
  if ! runuser -u finn -- env XDG_RUNTIME_DIR=/tmp/finn-runtime FINN_APKLAYER_CACHE=/opt/cache dbus-run-session -- /usr/local/bin/finn-apklayer-setup; then
    test -s /home/finn/.local/share/apklayer/runtime/current/runtime.json
  fi
'
docker cp finn-window:/boot/linux linux
docker cp finn-window:/boot/test.img initrd
truncate -s 18G guest.img
mkfs.ext4 -q guest.img
mkdir rootfs
sudo mount -o loop guest.img rootfs
trap 'sudo umount rootfs' EXIT
docker export finn-window | sudo tar -x --numeric-owner -C rootfs
sudo umount rootfs
trap - EXIT
docker rm finn-window
launcher=()
accel=(-accel tcg -cpu max)
if [[ -w /dev/kvm ]]; then accel=(-accel kvm -cpu host); fi
echo "Guest acceleration: ${accel[*]}"
guest_rc=0
timeout 55m "${launcher[@]}" qemu-system-x86_64 "${accel[@]}" -m 5G -smp 3 -display none -vga none -nic user,model=virtio-net-pci -no-reboot -serial stdio -kernel linux -initrd initrd -drive file=guest.img,format=raw,if=virtio -append "root=/dev/vda rw console=ttyS0 init=/opt/apklayer-init panic=1" | tee console.log || guest_rc=$?
mkdir -p finn-evidence
if sudo mount -o ro,noload,loop guest.img rootfs; then
  trap 'sudo umount rootfs' EXIT
  if sudo test -d rootfs/home/finn/finn-evidence; then
    sudo find rootfs/home/finn/finn-evidence -maxdepth 1 -type f -name '*.png' -exec cp -- {} finn-evidence/ \;
  fi
  sudo chown -R "$(id -u):$(id -g)" finn-evidence
  sudo umount rootfs
  trap - EXIT
fi
test "$guest_rc" -eq 0
grep -q '^FINN_STORE_PROBES_COMPLETED' console.log
