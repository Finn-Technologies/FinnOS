# Secure Boot on x86_64

`base/mkfinnsecure` builds an opt-in USB image for a single x86_64 UEFI machine.
Start with a trusted generic FinnOS ISO. The ordinary ISO keeps its original
boot menus and signing status.

## Before you start

- The firmware must allow USB boot and trust the Microsoft signature on the
  bundled shim. The paired shim and MokManager are pinned by package SHA-256
  in the builder. Firmware revocations and the owner's trust policy still apply.
- You must be authorized to enroll a Machine Owner Key (MOK) on this computer.
  Enrollment changes shim's persistent trust list. It leaves the firmware
  password, Secure Boot setting, and firmware signing keys alone. Anyone with
  the corresponding private key could authorize other boot software.
- Back up the target computer and USB separately. Keep the Windows disk
  recovery key available if device encryption is enabled.
- This is an experimental **clean GPT installation** for one system. It
  erases the selected disk. Dual boot, A/B slots, T2 hardware, boot repair,
  and automatic signing of kernel updates are outside this profile.

## Build the USB image

Use an unprivileged Linux account with Python 3.9+, OpenSSL supporting
`req -quiet`, curl, bsdtar, squashfs-tools, mkinitcpio (`lsinitcpio`), GNU cpio,
[ukify](https://www.freedesktop.org/software/systemd/man/latest/ukify.html)
with `--no-sign-kernel`, sbsigntools, sfdisk and mtools. The build creates
a private temporary directory on `/dev/shm`.
Allow at least 6 GiB of free space alongside the output. The build needs
neither loop devices nor mounted disk images.

```sh
base/mkfinnsecure --iso finnos-x86_64.iso --sha256 "$TRUSTED_ISO_SHA256" \
  --output finnos-secure.img
```

Obtain the expected digest from a trusted build record. The builder checks it
before extraction. Use a trusted checkout as well. The live UKI includes the
installer scripts and verification hook from this tree so an older base ISO
can use the same installation path. By default the builder downloads the two
pinned packages over HTTPS. For an offline build put the two package files
listed in `PACKAGES` in a directory and pass `--packages /path/to/directory`.

By default the build creates a fresh signing key in memory-backed temporary
storage, signs both unified kernel images (UKIs), verifies both signatures,
and removes the temporary key. Only the public certificate goes on the USB.
For a managed key, supply `--key /private/owner.key --cert /private/owner.pem`
together. Keep the PEM code-signing key private, outside the tree and media.
Use file mode 0600. Record the output SHA-256 and both certificate fingerprints
separately from the USB. Every build generates a new installed root UUID.

Write the resulting **raw image** to the entire intended removable drive
with an image writer and verify the written bytes. Copying the file into
a filesystem will leave the old bootloader in place.

## First startup

1. Boot the USB in UEFI mode. If Windows is installed, one route is
   Shift + Restart → Use a device → EFI USB Device.
2. With a new certificate, shim may show a blue **Verification failed**
   dialog. Acknowledge it, then press a key within the MokManager countdown.
   A firmware padlock or **Security Boot Fail** before the blue screen means
   the machine did not accept the first stage. Stop there and consult the
   device administrator or manufacturer.
3. Choose **Enroll key from disk** → **FINNOS** → **FINNOS.CER**.
   Choose **View key** and compare the complete displayed fingerprint to
   the one saved on the build computer. This version of MokManager shows
   the 20-byte SHA-1 fingerprint. Cancel if anything differs.
4. If you accept the trust change, choose **Continue** → **Yes** → **Reboot**.
   Select the USB again if the computer returns to Windows. Keep Secure Boot
   enforcement on throughout. If enrollment is blocked, stop.
5. Wait for the live system check. In Recovery, open Terminal and run
   `bootctl status --no-pager` to check Secure Boot, then
   `lsblk -o NAME,SIZE,MODEL,TRAN,MOUNTPOINTS` to confirm disk identity.
   You can shut down here without installing. Recovery shows the device
   path and capacity before the model. The active medium and read-only
   drives are unavailable as targets. In Disk Utility, check the path
   on each confirmation before changing a partition or partition table.
6. **Only for a planned clean install after verifying backups**, choose
   **Install FinnOS** → **Erase disk · Single system**. On a current signed
   USB this is the only install mode. Confirm the exact internal disk and
   size. Proceeding erases the entire drive, including Windows. Recovery
   uses GPT with a 1 GiB EFI partition, a 1 MiB reservation and one ext4
   root. Only the signed UEFI path boots this system. Older base ISOs may
   still show A/B or offer an offline Recovery partition. Choose a single
   system and clear **Save offline Recovery partition** on those builds.
7. After the installer finishes, shut down and remove the USB. Test a cold
   start from the internal drive before relying on the system. Keep the
   signed USB for diagnostics. This profile has no signed on-disk Recovery
   entry, reinstall or startup repair. The installer rejects these modes
   before partitioning, even when invoked from Terminal.

To retire this key, first arrange another trusted boot path. On a system
with [mokutil](https://manpages.debian.org/trixie/mokutil/mokutil.1.en.html),
identify the matching certificate with `mokutil --list-enrolled`, request its
deletion with `mokutil --delete /path/to/FINNOS.CER` and confirm that specific
key in MokManager on reboot. Removing it can prevent both images from starting.

## What is verified

The firmware verifies shim. [Shim](https://github.com/rhboot/shim/blob/main/README.md)
validates the owner-signed UKI at its standard second-stage path
`EFI/BOOT/grubx64.efi`. That filename contains the UKI itself. The signature
covers systemd-stub, the kernel, the initramfs and the command line together.
The builder leaves the embedded kernel unsigned as a standalone executable.

The live UKI embeds a SHA-256 manifest for the external system image, installation
payload and signed loader pair. The initramfs verifies it before mounting the
system image. A mismatch stops boot. The installer rechecks the payload before
partitioning. It formats the new root with the UUID embedded in the installed
UKI, deploys shim, MokManager and the **installed** UKI to the internal EFI
system partition, checks the copied bytes, and registers the UEFI entry.
The EFI partition mounts at `/boot` with `umask=0077` so that only root can
read the boot loader's random seed. The live serial login overrides are
removed during installation.

This checks the live image at startup. It does not provide continuous block
verification, disk encryption, TPM attestation or protection against later
changes to a writable installed root. The signed installed UKI contains a
specific kernel and initramfs. Ordinary kernel and initramfs updates will
leave it unchanged and can remove modules it needs. Keep this profile on
test machines until a replacement UKI has been signed for the existing
root UUID, trusted and tested. A fresh installer build generates a different
UUID and cannot serve as an in-place kernel update.

## Verification checklist

Run `python3 -m unittest tests.test_secure_boot tests.test_recovery_installer`
and the regular host suites.
Use a disposable UEFI VM with a fresh copy of Microsoft-enrolled OVMF variables,
SMM enabled, a read-only USB image and a blank virtual disk. Check all of these
before using a new loader pair or changing the image profile.

- The ordinary unsigned image is rejected under enforcement.
- The signed USB requires owner confirmation for a new key. The certificate
  fingerprint matches the recorded value.
- A copy with one changed byte in the live filesystem stops before Recovery.
- The intact USB reaches Recovery with Secure Boot enabled.
- A clean installation starts from the virtual disk with the USB disconnected
  and the same enrolled variables. Check the root device with `findmnt /`,
  the EFI mount masks with `findmnt /boot`, and the Secure Boot state with
  `bootctl status --no-pager`.

VM coverage cannot establish what a particular physical firmware trusts.
