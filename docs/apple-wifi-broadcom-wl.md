# Broadcom wl on a late-2013 iMac

The late-2013 to mid-2015 iMacs (iMac14,x and iMac15,1) have a Broadcom
BCM4360 (`14e4:43a0`). No in-kernel Linux driver supports that chip. Wi-Fi
works only with Broadcom's proprietary `broadcom-wl` driver.

FinnOS does not ship that driver. It is proprietary, it builds against every
kernel, and it cannot be redistributed with an MIT image. Settings → Network →
**Apple Wi-Fi** names the requirement and offers an **Install** button that
runs this helper after a licence notice. This page is the manual path for a
user who accepts Broadcom's licence.

## One command

```sh
sudo finn-apple-wifi install-wl --accept-license
```

The helper:

1. checks that the machine has a BCM4360 (`14e4:43a0`);
2. installs `base-devel`, `dkms` and `linux-headers`;
3. clones `broadcom-wl-dkms` from the AUR, builds it with `makepkg` and
   installs the package;
4. writes `/etc/modprobe.d/broadcom-wl.conf` (the list below) so the
   in-kernel Broadcom drivers stay off the card;
5. unloads those drivers and loads `wl`.

Then check the result:

```sh
nmcli device status
dkms status
```

`nmcli` should list a Wi-Fi device. If it does not, reboot once.

## Manual steps

The same steps by hand, if you want to read every command first:

```sh
sudo pacman -S --needed base-devel dkms linux-headers
git clone --depth 1 https://aur.archlinux.org/broadcom-wl-dkms.git /tmp/broadcom-wl-dkms
cd /tmp/broadcom-wl-dkms
makepkg -si
```

`makepkg` must run as your user, not as root. It asks you to confirm the build
and for your password when it installs the package. The helper builds without
further prompts after the licence step and installs the package itself, so it
also works when Settings starts it without a terminal.

Then keep the in-kernel drivers away from the card:

```sh
sudo tee /etc/modprobe.d/broadcom-wl.conf >/dev/null <<'EOF'
blacklist b43
blacklist b43legacy
blacklist ssb
blacklist bcma
blacklist brcmsmac
blacklist brcmfmac
blacklist bcm43xx
EOF
sudo modprobe -r b43 b43legacy ssb bcma brcmsmac brcmfmac
sudo modprobe wl
```

## Kernel updates

DKMS rebuilds `wl` for a new kernel. After an update, `dkms status` should show
the module for the running kernel. If it is missing, run:

```sh
sudo dkms autoinstall
```

The helper picks the headers for the running kernel: `linux-headers`,
`linux-lts-headers`, `linux-zen-headers` or `linux-hardened-headers`.

## Remove it

```sh
sudo pacman -Rns broadcom-wl-dkms
sudo rm /etc/modprobe.d/broadcom-wl.conf
```

Reboot. The in-kernel drivers bind again, but the BCM4360 still has no working
driver, so Wi-Fi stays off.

## Limits

- This was not run on a physical iMac here. The commands are the standard
  Arch/AUR path for this chip; the helper's chip check and licence refusal were
  tested, the build was not.
- `broadcom-wl-dkms` is a third-party AUR package. Read its `PKGBUILD` before
  you build it.
- The driver is Broadcom's proprietary code. Installing it is your choice, and
  the licence is Broadcom's, not FinnOS's.
- Secure Boot must be off, or the module must be signed with your own key.
