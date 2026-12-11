# Operating system ecosystem research and integration study

**Status:** research and architecture proposal. No installer code was added and no
live installation was executed in this study.
**Date:** 2026-12-10
**Angius baseline:** `b7881e0` (`Release Angius 0.1.0 foundation`)
**Primary scope:** Linux (Debian 13 trixie, Arch Linux, Alpine), macOS, and
Windows, including both guest-OS and host-platform implications.
**Out of scope:** implementing a Linux distribution, maintaining a kernel
package, a desktop environment, guest-session management, or a macOS/Windows
licensing program.

This document answers three questions:

1. How do the official Linux, macOS, and Windows installation and boot systems
   actually work?
2. Which of those ecosystems can Angius legally and technically support, and
   under what constraints?
3. What must Angius add so it can install a guest into a virtual disk, boot that
   disk, and report the result honestly?

The Linux recommendations are deliberately distribution-independent. Debian and
Arch are data-driven providers behind one Angius installation contract, not
branches inside `MachineManager`. macOS and Windows are treated as separate
ecosystems with their own licensing, firmware, automation, and backend
constraints; they are not forced into the Linux installer model.

## 1. Executive summary

Angius already boots official installer media, but it does not install a guest
operating system. The current path is:

```text
create blank disk -> attach ISO -> boot ISO -> wait for a serial boot marker
```

That proves the virtual machine and QEMU backend work. It does not prove that a
guest is installed, that a bootloader exists, or that the disk boots without the
installation medium. The current `qemu_boot` test explicitly checks for
`Welcome to Alpine Linux`, `Kernel`, or `login:` in a serial log; it does not
install anything.

The shortest honest path to an installed guest is:

1. Keep the official installer media as the installation source.
2. Automate the distribution's own installer instead of reimplementing it.
3. Give QEMU a bidirectional serial console, not an output-only log.
4. Separate the installation boot from the installed-disk boot.
5. Verify the installed disk by booting it again without the installer media.
6. Report `InstalledUnverified` until that second boot succeeds.

For Debian, the best first target is the Debian Installer in automated
(preseed) mode. Debian's installer already calls `debootstrap`, installs the
kernel, and installs GRUB. For Arch, the best first target is the official
Arch ISO with `archinstall` driven by a JSON configuration. `pacstrap` is a
lower-level builder, not a complete installer, and should not be the first
integration path.

Two lower-level rootfs builders are useful later, but they are not substitutes
for an installer:

- `debootstrap` produces a Debian base root filesystem, but does not install a
  bootloader. Debian's own manual says to install a kernel and then install and
  configure GRUB separately.
- `pacstrap` produces an Arch root filesystem from a mounted target, but the
  Arch installation guide still requires an initramfs and a bootloader before
  the system can boot.

Neither builder should run against the host root filesystem. If Angius uses
them, it must do so inside an isolated builder VM or an isolated chroot with an
explicitly mounted target disk.

The three ecosystems are not equally ready for Angius:

- **Linux is the near-term target.** Official installer media, unattended
  installation, free redistribution, and a serial console make Debian the best
  first implementation. Arch is feasible but more fragile because its ISO is
  not directly appendable and `archinstall` is version-sensitive.
- **Windows is a supported guest candidate, not a drop-in Linux profile.**
  Windows 11 requires UEFI, TPM 2.0, Secure Boot capability, 4 GB RAM, and
  64 GB storage. Installation needs an `Autounattend.xml`, virtio storage and
  network drivers, and a licensing decision. Windows Server 2025 is the easier
  first Windows target: Server Core is headless, the evaluation is 180 days, and
  TPM/Secure Boot are required for Secured-core features rather than every
  installation. Windows 11 client adds OOBE, Microsoft-account, TPM, and
  supported-CPU constraints.
- **macOS is not a general Angius guest.** Apple's license permits macOS
  virtualization only on Apple-branded hardware, with at most two additional
  instances per Mac and only for development, testing, macOS Server, or personal
  non-commercial use. Apple's documented macOS-in-a-VM path is the
  Virtualization framework, whose macOS guest sample targets Apple silicon; it
  is not QEMU. Angius on Linux must mark macOS guests unsupported, not
  "experimental with a patched ISO."

The host-platform picture is also asymmetric. Linux x86_64 is the only
runtime-verified Angius host. macOS hosts can use QEMU with Hypervisor.framework
and Unix sockets, but Angius has no verified macOS host port. Windows hosts can
use QEMU with WHPX, but the current Unix-socket QMP path is not verified there;
a Windows port would need either a supported Unix-socket build or a named-pipe
or authenticated TCP transport. Neither host port is part of this study's
verified work.

## 2. Method and evidence level

The study used official distribution documentation, official source
repositories, and the Angius source tree. It did not use third-party tutorials
as authoritative sources.

| Evidence | What it establishes |
| --- | --- |
| Official Debian and Arch documentation | Installer behavior, boot sequence, supported automation, minimum requirements |
| Official Apple documentation and license | macOS virtualization limits, Apple silicon VM install path, Apple boot chain |
| Official Microsoft documentation | Windows 11/Server requirements, unattended setup, BCD/boot, licensing and evaluation terms |
| Official source repositories | `debootstrap`, Debian Installer components, `arch-install-scripts`, `archinstall`, `archiso`, `virtio-win` |
| Angius source inspection | Current capabilities and the exact gaps that must be closed |
| Kernel, systemd and QEMU documentation | Initramfs/rootfs handoff, TPM, accelerators, and virtual-machine boot semantics |
| Not executed | No live Debian, Arch, Windows, or macOS installation was run; QEMU, swtpm, and macOS hardware were not available when this study was written |

The last row matters. Nothing in this document should be read as a claim that a
particular installer path has already booted on this host. The default Angius
unit tests do not require QEMU. The real QEMU boot test is `#[ignore]` and only
runs when explicitly selected with `--ignored`, `ANGIUS_TEST_ISO`,
`ANGIUS_TEST_ISO_SHA256`, and an AvanT library path.

## 3. Current Angius baseline

### 3.1 What exists

The current implementation is a clean foundation:

- `src/config.rs` defines `angius.machine/v1`, CPU topology, memory backing,
  firmware, disk, network, display, and backend selection.
- `src/guest.rs` defines `angius.guest/v1` profiles and verifies ISO, disk, or
  kernel/initrd artifacts with SHA-256.
- `src/ahr.rs` translates a `MachineConfig` into an `avant.ahr/v1` document.
- `src/avant/` loads AvanT through the versioned C ABI and exposes validation,
  build, capacity, and execution reports.
- `src/backend/qemu.rs` builds a QEMU command, starts QEMU, talks QMP over a
  Unix socket, and captures a serial log.
- `src/storage.rs` creates sparse raw disks or qcow2 disks through `qemu-img`.
- `src/network.rs` supports isolated or user-mode networking with loopback-only
  host forwards.
- `src/manager.rs` implements `Defined -> Validated -> Created -> Running ->
  Stopped -> Released`.

The existing test suite passes: 38 unit tests, 3 native AvanT provider tests,
and 1 QEMU boot test that skips unless configured. This is a good base to
evolve, not a base to replace.

### 3.2 Exact gaps for installation

| Gap | Current behavior | Consequence |
| --- | --- | --- |
| No installation lifecycle | `MachineManager` goes from `Created` to `Running` by booting the configured media | An ISO boot is treated as the final state; there is no installed state |
| Serial is output-only | QEMU uses `-serial file:<runtime>/serial.log` | Angius can watch, but cannot answer an installer prompt or run a command |
| Install media and boot media are the same field | `GuestOsProfile.boot_source` selects ISO, disk, or kernel | There is no way to say "install from this ISO, then boot the disk" |
| ISO boot is fixed | `BootSource::Iso` always uses `-cdrom` and `-boot order=d` | No preseed command line and no post-install boot transition |
| Kernel boot has no package source | `BootSource::Kernel` only passes `-kernel`, `-initrd`, `-append` | A Debian netboot installer cannot find packages unless the network is configured |
| Disk minimum is too low | `MIN_DISK_BYTES = 64 MiB` | A Debian or Arch install will fail or be unusably small |
| No distribution-specific minimum disk | `GuestOsProfile` has minimum RAM only | Arch's practical root size and Debian's installer requirements are not enforced |
| Arch profile is UEFI-only | `arch_linux_iso` sets `FirmwareRequirement::UefiOnly` | Arch on BIOS is rejected even though Arch supports BIOS with the right bootloader |
| Network is optional by default | `NetworkConfig::Disabled` is the default and Debian/Arch profiles do not require virtio-net | A netinst or `archinstall` run fails at package download |
| UEFI variables are not durable | `release()` removes the runtime directory | OVMF variable state and boot entries can be lost |
| No post-install verification | No boot of the installed disk and no marker | "Installed" cannot be distinguished from "installer ran" |
| AvanT validation is not boot validation | `AhrDocument` storage uses `backing: "none"` and `required: false` | AvanT `accepted: true` means the artificial resource model is coherent, not that a guest can boot |
| No image manager | Caller supplies media and checksum | No pinned release catalog, download cache, or signature policy |
| SHA-256 only | `GuestManager` verifies SHA-256 | No OpenPGP verification of official media |

### 3.3 What AvanT does and does not decide

AvanT owns the artificial-hardware model. It validates CPU, memory, and
software-GPU capacity and reports physical, artificial, backed, unavailable, and
execution capacity separately. It does not install a guest OS and does not own
a Linux distribution.

Therefore:

- Do not add Debian, Arch, GRUB, `debootstrap`, `pacstrap`, or `archinstall`
  logic to AvanT.
- Do not treat AvanT's `accepted: true` as a guest boot guarantee.
- Keep disk, firmware, network, installer, and boot verification in Angius.
- Use AvanT only for machine validation, capacity accounting, and execution
  reports.

This preserves the boundary described in `docs/avant-integration.md` and
`docs/architecture.md`.

## 4. Debian 13 (trixie)

### 4.1 Release and media

Debian 13 is codenamed trixie. The current point release at the time of this
study is 13.8. Debian publishes installation media for several architectures,
including amd64 and arm64. The amd64 netinst image is the smallest network
installer; complete CD/DVD sets are also published. Separate netboot and
`hd-media` trees provide a kernel and initrd for direct boot.

The official media page and checksum files are the source of truth:

- <https://www.debian.org/CD/netinst/>
- <https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/>
- <https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/SHA256SUMS>
- <https://www.debian.org/CD/verify.en.html>

At the time of this study, the amd64 netinst image was:

```text
debian-13.8.0-amd64-netinst.iso
SHA-256 3770c7a54890f7574a68a8b402e553806a81d6bccfb379554caad3a9a857931e
```

That value is an example, not a permanent constant. A release descriptor must
pin the release and store the checksum from the official `SHA256SUMS` file. It
must not fetch "latest" and silently accept whatever arrives.

Debian also publishes official cloud images under `cloud.debian.org`. Those are
a separate provisioning path, not an installer. They can be considered later
for fast provisioning, but they require their own image verification and
first-boot configuration.

### 4.2 Debian Installer architecture

The Debian Installer (`debian-installer`, often abbreviated `d-i`) is not one
monolithic program. It is a modular system of `udeb` packages loaded by the
installer environment. The official installer-team repository lists the
components, including:

- `main-menu` and `anna` for the installer menu and package loading;
- `hw-detect` for hardware detection;
- `partman-base`, `partman-auto`, and the filesystem/partitioning modules;
- `base-installer` for the base system;
- `apt-setup` for package sources;
- `grub-installer` for the bootloader;
- `finish-install` for the final steps.

Sources:

- <https://salsa.debian.org/installer-team/d-i>
- <https://salsa.debian.org/installer-team/d-i/-/raw/master/.mrconfig>
- <https://salsa.debian.org/installer-team/partman-base>
- <https://salsa.debian.org/installer-team/partman-auto>
- <https://salsa.debian.org/installer-team/grub-installer>

The important architectural fact is in the `base-installer` README:

> "The bootstrap-installer udeb is responsible for calling debootstrap to
> install the base system, as well as selecting and installing a kernel."

Source:
<https://salsa.debian.org/installer-team/base-installer/-/raw/master/README>

In other words, the Debian Installer is already the orchestration layer that
Angius would otherwise have to write. Reusing it is safer than reimplementing
partitioning, package selection, kernel installation, and GRUB setup.

The normal amd64 path installs GRUB. The Debian installation guide says:

> "The amd64 boot loader is called 'grub'."
>
> "By default, grub will be installed on the UEFI partition/the Boot Record of
> the primary drive..."

Source:
<https://www.debian.org/releases/trixie/amd64/ch06s03.en.html>

### 4.3 Automated installation with preseeding

Debian supports unattended installation through preseeding. A preseed file is a
debconf answer file. The installer can fetch it from a URL, a file on the
medium, or an initrd.

The key boot parameters are:

```text
auto=true priority=critical
url=http://10.0.2.2:PORT/preseed.cfg
```

`auto=true` is an alias for `auto-install/enable`; `priority=critical` stops
questions below critical priority. Debian documents both aliases and the
automatic mode here:

- <https://www.debian.org/releases/trixie/amd64/ch04s06.en.html>
- <https://www.debian.org/releases/trixie/amd64/apbs02.en.html>
- <https://wiki.debian.org/DebianInstaller/Preseed>

A preseed can control partitioning with `partman-auto`. Debian documents
predefined recipes (`atomic`, `home`, `multi`, `server`, `small_disk`) and
custom recipes through `partman-auto/expert_recipe`. A custom recipe is the
right choice when Angius needs a predictable layout:

```text
d-i partman-auto/disk string /dev/vda
d-i partman-auto/method string regular
d-i partman-auto/choose_recipe select atomic
```

The predefined `atomic` recipe is only a starting point. For UEFI, the selected
recipe must create an EFI system partition. For BIOS with GPT and GRUB, it must
create a BIOS boot partition. The installer can own these details, but Angius
must validate that the chosen layout and firmware agree.

`preseed/late_command` runs near the end of the installation, while `/target`
is still mounted. Debian documents that it can chroot into `/target` or use
`in-target`:

```text
d-i preseed/late_command string \
  in-target sh -c 'echo angius-installed > /var/lib/angius-install-marker'
```

Source:
<https://www.debian.org/releases/trixie/amd64/apbs05.en.html>

That marker is not proof of boot. It only proves the installer reached its late
stage. Angius still has to boot the installed disk and observe a boot marker.

### 4.4 Serial console

Debian's installer supports serial console. The installation guide says to pass
`console=device`, for example `console=ttyS0,9600n8`, and notes that typical
speeds include 115200. It also says to put the option after `---` so that it is
copied into the installed bootloader configuration:

> "Be sure to specify this option after '---', so that it is copied into the
> bootloader configuration for the installed system..."

Source:
<https://www.debian.org/releases/trixie/amd64/ch05s03.en.html>

For a text installer over serial, Debian also documents
`DEBIAN_FRONTEND=text` as preferable. The default serial terminal type is
`vt102`.

A practical command line is:

```text
auto=true priority=critical DEBIAN_FRONTEND=text \
netcfg/choose_interface=auto netcfg/dhcp_timeout=60 \
url=http://10.0.2.2:PORT/preseed.cfg \
--- console=ttyS0,115200n8
```

The exact placement of `---` matters: options before it configure the
installer; options after it are copied to the installed bootloader. Angius
should generate this string from a plan, not concatenate it ad hoc.

### 4.5 `debootstrap`: what it is and what it is not

`debootstrap` is the official Debian base-system installer used by the Debian
Installer. Debian's installation guide calls it "the utility used by the Debian
installer, and recognized as the official way to install a Debian base system."

Source:
<https://www.debian.org/releases/trixie/amd64/apds03.en.html>

`debootstrap` has two stages. The first stage downloads and unpacks packages;
the second stage configures the base system. The upstream README explicitly
describes a multi-stage QEMU rootfs use case:

> "If you are running a multi-stage boot strap (for example for a QEMU rootfs)
> you don't even need root..."
>
> "Of course you will need to execute the second stage as root to finish the
> bootstrap..."

Source:
<https://salsa.debian.org/installer-team/debootstrap/-/raw/master/README>

But `debootstrap` does not make the system bootable. Debian's guide says:

> "Note that debootstrap does not install a boot loader, but you can use apt
> inside your Debian chroot to do so."

It then tells the operator to install a kernel package (`linux-image-...`) and
to install and configure GRUB (`grub-install`, `update-grub`). A console-only
debootstrap install needs roughly 647 MB according to the same appendix, but a
normal Debian installer installation with the "no desktop" recommendation is
4 GB.

Sources:

- <https://www.debian.org/releases/trixie/amd64/apds03.en.html>
- <https://www.debian.org/releases/trixie/amd64/ch03s04.en.html>

Conclusion: `debootstrap` is a useful builder backend for a future
"rootfs-only" path, but it is not a replacement for the Debian Installer and it
must not be the first integration target.

### 4.6 Debian boot process

The Debian boot chain on amd64 is:

```text
UEFI or BIOS
  -> GRUB (or another bootloader)
  -> Linux kernel + initrd
  -> initramfs
  -> root filesystem
  -> systemd
```

For UEFI, GRUB is installed on the EFI system partition and a boot entry points
at it. For BIOS, GRUB is installed in the MBR or a BIOS boot partition. The
installer can install GRUB automatically; a manual debootstrap install must do
it explicitly.

The installed system needs:

- a kernel image and matching initramfs in `/boot`;
- a bootloader entry that names the root device and kernel command line;
- an `/etc/fstab` that mounts the root filesystem correctly;
- a serial console configuration if Angius must observe the boot.

Debian's installer handles these on the normal path. This is the strongest
argument for using the installer rather than a host-side rootfs builder.

### 4.7 Debian integration requirements for Angius

A Debian installation plan must carry:

- release and point release, e.g. `13.8.0`;
- architecture, e.g. `amd64` or `arm64`;
- media: netinst ISO, complete ISO, or netboot kernel/initrd;
- a verified SHA-256 for every downloaded artifact;
- optional OpenPGP verification against Debian's signing keys;
- package source: network mirror or attached ISO;
- disk layout and minimum size;
- firmware mode: BIOS or UEFI;
- bootloader: GRUB;
- serial console device and baud rate;
- preseed document and its integrity check;
- installer timeout and log capture policy;
- post-install boot verification policy.

For a fully automated first implementation, prefer:

```text
Debian netboot linux + initrd.gz
  + netinst ISO attached as package source
  + preseed URL over QEMU user networking
  + console=ttyS0,115200n8
  + -no-reboot
```

The netboot `linux` and `initrd.gz` are published in the installer tree with
their own SHA-256 entries:

- <https://deb.debian.org/debian/dists/trixie/main/installer-amd64/current/images/>
- <https://deb.debian.org/debian/dists/trixie/main/installer-amd64/current/images/SHA256SUMS>

Using the netboot kernel/initrd avoids having to extract a kernel from the ISO
and lets Angius pass a preseed command line directly with QEMU `-append`. The
ISO can still be attached with `-cdrom` so the installer has a local package
source; the network is still required for a netinst install unless the ISO
contains the needed packages.

## 5. Arch Linux

### 5.1 Release and media

The Arch Linux release at the time of this study is `2026.12.01`. The official
download page lists:

- kernel `7.3.6`;
- ISO size approximately `1.2 GB`;
- SHA-256 checksums and PGP signatures;
- a bootstrap tarball for installing from an existing Linux system.

Sources:

- <https://archlinux.org/download/>
- <https://archlinux.org/releng/releases/2026.12.01/>
- <https://geo.mirror.pkgbuild.com/iso/2026.12.01/>

At the time of this study:

```text
archlinux-2026.12.01-x86_64.iso
SHA-256 f8afaefe7db7f33017f6b510526f565867b4482977c68e8b2d3b6471f274f468

archlinux-bootstrap-2026.12.01-x86_64.tar.zst
SHA-256 9aae9261f3cbbbec396f73ca0173834f0f451e33679ad753f1a80a0dec7eeb0c
```

Again, these are pinned examples. A production catalog must verify the
signature and checksum from `archlinux.org`, not from a random mirror.

### 5.2 The live ISO

The Arch ISO is an archiso image. The Arch installation guide states:

> "The ISO uses systemd-boot for UEFI and syslinux for BIOS booting."

Source:
<https://wiki.archlinux.org/title/Installation_guide>

The live environment boots into a root shell on a virtual console. The
installation guide then requires:

1. verify the boot mode (`/sys/firmware/efi/fw_platform_size`);
2. connect to the network;
3. partition the disk;
4. format the partitions;
5. mount the root and, for UEFI, the EFI system partition;
6. run `pacstrap` to install `base` and additional packages;
7. generate `/etc/fstab` with `genfstab`;
8. `arch-chroot` into the new system;
9. set timezone, locale, hostname, network, root password, and users;
10. create the initramfs if needed;
11. install a bootloader;
12. reboot and remove the installation medium.

Arch's installation guide says `mkinitcpio` is usually already run when the
kernel package is installed by `pacstrap`. It only needs to be re-run for LVM,
encryption, RAID, or a changed keymap:

> "Creating a new initramfs is usually not required, because mkinitcpio was run
> on installation of the kernel package with pacstrap."

Source:
<https://wiki.archlinux.org/title/Installation_guide#Initramfs>

### 5.3 `archinstall`

`archinstall` is the guided/automated installer shipped on the Arch ISO. It can
also be used as a Python library. The official README documents a declarative
mode:

```text
archinstall --config <path or URL> --creds <path or URL>
```

The general configuration and the credentials are separate files. Credentials
are hashed with `yescrypt` by default; the README warns that disk-encryption
passwords cannot be hashed because they must be applied to the disk. The README
also notes that the ISO has a 256 MiB copy-on-write space by default.

Sources:

- <https://github.com/archlinux/archinstall>
- <https://wiki.archlinux.org/title/Archinstall>

`archinstall` is the best first Arch automation target because it owns
partitioning, package installation, user creation, initramfs, and bootloader
selection. It is also version-sensitive: the JSON schema and available options
can change between releases. Angius must pin the ISO and validate the
configuration against the `archinstall` version shipped in that ISO. It must
not assume that a configuration accepted by one ISO will be accepted by
another.

### 5.4 `pacstrap` and `arch-chroot`

`arch-install-scripts` provides `pacstrap`, `genfstab`, and `arch-chroot`.

`pacstrap` assumes the target filesystems are already partitioned, formatted,
and mounted. Its header lists four assumptions: the user has partitioned,
formatted, and mounted partitions on `/mnt`; the network is functional; the
arguments are valid pacman targets; and a valid mirror appears in
`/etc/pacman.d/mirrorlist`. It uses the host's `/etc/pacman.conf` and pacman
hooks unless given `-C`; it requires root unless `-N` is used for unshare mode.
Its usage text says:

> "pacstrap installs packages to the specified new root directory. If no
> packages are given, pacstrap defaults to the 'base' group."

Source:
<https://gitlab.archlinux.org/archlinux/arch-install-scripts/-/blob/master/pacstrap.in>

`arch-chroot` bind-mounts `/dev`, `/proc`, `/sys`, and `/run` into the target
and then chroots. The ArchWiki warns that `arch-chroot` in non-systemd mode
does not operate on UEFI variables; use `arch-chroot -S` when a boot entry must
be created in the chroot. This is directly relevant to `systemd-boot`.

Sources:

- <https://gitlab.archlinux.org/archlinux/arch-install-scripts>
- <https://wiki.archlinux.org/title/Systemd-boot>

`pacstrap` is therefore a builder primitive, not an installer. It is useful
for a future "build rootfs on a mounted disk image" backend, but the first Arch
integration should use `archinstall` from the official ISO.

### 5.5 Installing from an existing Linux host

Arch also publishes a bootstrap tarball. The official ArchWiki procedure is:

```text
tar xf archlinux-bootstrap-x86_64.tar.zst --numeric-owner
# edit /tmp/root.x86_64/etc/pacman.d/mirrorlist
# enter the chroot with arch-chroot or manual bind mounts
# pacman-key --init
# pacman-key --populate
# install packages with pacstrap
```

The `--numeric-owner` option is explicitly required to preserve UID/GID
numbers. The ArchWiki also warns that `pacstrap` uses the host's
`/etc/pacman.conf` and pacman hooks, which can change the target installation.

Source:
<https://wiki.archlinux.org/title/Install_Arch_Linux_from_existing_Linux>

This path is useful for a builder VM, but it is not a good default for Angius:
it requires an Arch-capable chroot, a working pacman keyring, and a mounted
target. It also risks host configuration leaking into the guest.

### 5.6 Arch boot process

Arch's boot process is documented separately from the installation guide:

```text
UEFI or BIOS
  -> systemd-boot or GRUB (or another bootloader)
  -> Linux kernel + initramfs
  -> root filesystem
  -> systemd
```

Key facts:

- systemd-boot is UEFI-only. It can only launch EFI executables from the ESP or
  an XBOOTLDR partition on the same disk.
- `bootctl install` installs systemd-boot to the ESP, creates a UEFI boot entry,
  and makes it first in the boot order.
- GRUB supports both BIOS and UEFI.
- The bootloader must be able to read the kernel and initramfs. A separate
  `/boot` with a universally supported filesystem is often the practical
  choice.
- Arch installation media do not support Secure Boot; Secure Boot must be
  disabled to boot the ISO, and can be configured after installation.

Sources:

- <https://wiki.archlinux.org/title/Arch_boot_process>
- <https://wiki.archlinux.org/title/Systemd-boot>
- <https://wiki.archlinux.org/title/GRUB>

### 5.7 Arch integration requirements for Angius

An Arch installation plan must carry:

- release, e.g. `2026.12.01`;
- architecture, `x86_64` for the current ISO;
- ISO path and SHA-256;
- optional PGP signature and verification policy;
- firmware mode: UEFI preferred; BIOS requires GRUB or syslinux;
- bootloader: systemd-boot for UEFI, GRUB for BIOS;
- disk layout: ESP (1 GiB suggested by Arch), root (Arch's example suggests
  23–32 GiB for a general installation), optional swap;
- `archinstall` configuration and credentials, or a scripted `pacstrap` plan;
- network: required for package download;
- serial console: `console=ttyS0,115200` and a serial getty on the installed
  system;
- installer timeout and log capture;
- post-install boot verification.

The official installation guide gives a minimum of 512 MiB RAM and says a
basic installation takes less than 2 GiB of disk. That is not a practical
default for a usable guest. Angius should use a larger default, for example
8 GiB minimum and 16–32 GiB recommended, and let the caller choose.

### 5.8 The Arch automation problem

There is an important asymmetry between Debian and Arch:

- Debian's installer kernel can be booted directly with `-kernel`, `-initrd`,
  and `-append`, so a preseed URL can be supplied without touching the ISO.
- The Arch ISO's kernel is inside the ISO. QEMU's `-append` only applies with
  `-kernel`, so Angius cannot pass `console=ttyS0` or an `archinstall` command
  through `-append` while booting the ISO as a CD-ROM.

There are three honest options:

1. **Drive the ISO boot menu over serial.** Use the ISO's systemd-boot (UEFI)
   or syslinux (BIOS) menu to add `console=ttyS0,115200`, then run
   `archinstall --config ...` from the serial shell. This is automatable with
   QEMU key injection, but it is brittle and version-sensitive.
2. **Remaster a small Arch ISO with archiso.** Embed an `archinstall`
   configuration and a systemd unit that runs it automatically. This is more
   reproducible but adds an ISO build and signing step.
3. **Use the official Arch cloud image or a builder VM.** This avoids the
   interactive ISO but introduces a different image/provisioning path.

For the first implementation, option 1 is acceptable only as an experimental
path with explicit limitations. Option 2 is the better long-term production
path if Angius must install Arch unattended. Option 3 is a separate feature.

This asymmetry is a strong reason to implement Debian first.

## 6. Alpine Linux (existing smoke guest)

Alpine is not one of the two primary targets, but the existing Angius QEMU test
boots Alpine media and waits for `Welcome to Alpine Linux`. That test proves
the QEMU backend can boot a Linux guest; it does not prove installation.

Current Alpine release at the time of this study: `3.24.4` (released
2026-11-05). Alpine uses `setup-alpine` and `setup-disk` for system-disk
installation. `setup-alpine` can be influenced by environment variables such as
`USE_EFI=1` and `BOOT_SIZE=512`; it partitions a disk, installs a bootloader
(syslinux or GRUB depending on mode), and configures the system. Alpine uses
musl libc and OpenRC, not glibc and systemd.

Sources:

- <https://alpinelinux.org/downloads/>
- <https://alpinelinux.org/releases/>
- <https://wiki.alpinelinux.org/wiki/Installation>

Alpine is a useful third provider later because it is small and fast. It should
not be treated as "just another Debian" because its init system, bootloader,
package manager, and installer are different.

## 7. Cross-distribution model

### 7.1 Invariants

Every Linux installation path in this study has the same high-level shape:

```text
firmware
  -> bootloader or installer boot entry
  -> kernel + initramfs
  -> initramfs discovers/mounts root
  -> init process
```

And every installation path has the same high-level task list:

```text
verify media
  -> partition/format target
  -> install base packages
  -> install kernel + initramfs
  -> install bootloader
  -> configure fstab/network/users
  -> reboot
  -> verify installed disk
```

The differences are in who performs those tasks and how they are automated.

### 7.2 Comparison

| Concern | Debian 13 | Arch Linux | Alpine |
| --- | --- | --- | --- |
| Installer | Debian Installer (`d-i`) | archiso live environment + `archinstall` | `setup-alpine` / `setup-disk` |
| Automation | preseed | `archinstall --config/--creds` | environment variables / scripted answers |
| Base system | `debootstrap` (called by `base-installer`) | `pacstrap` | `setup-disk` |
| Package manager | apt/dpkg | pacman | apk |
| Init | systemd | systemd | OpenRC |
| Bootloader | GRUB | systemd-boot (UEFI) or GRUB (BIOS) | syslinux or GRUB |
| Firmware | BIOS or UEFI | UEFI preferred; BIOS with GRUB | BIOS or UEFI |
| Serial console | `console=ttyS0,115200n8` | `console=ttyS0,115200` | kernel console + `/etc/inittab` |
| Practical minimum disk | 4 GB installer recommendation; ~647 MB debootstrap console root | <2 GB basic; 23–32 GB suggested layout | small, but depends on packages |
| Network during install | required for netinst; optional with full ISO | required | required for package download |
| Secure Boot | possible after install | ISO does not support Secure Boot; configure after install | depends on bootloader |

### 7.3 What Angius should not abstract away

A distribution-independent API must not pretend that all installers are the
same. These differences must remain explicit in the plan and report:

- bootloader choice and firmware mode;
- disk layout and minimum size;
- package source and network requirement;
- installer automation format;
- serial console configuration;
- init system and first-boot behavior;
- verification method.

The abstraction should hide *how* the installer is driven, not *what* the
distribution requires.

## 8. Kernel, initramfs, and QEMU facts that constrain the design

### 8.1 Initramfs and root filesystem

The Linux kernel can mount an initial ramfs/initramfs. The kernel's documentation
describes initramfs as a cpio archive that is unpacked into rootfs; if it
contains `/init`, the kernel executes it. The initramfs is responsible for
finding and mounting the real root filesystem, then switching to it.

Source:
<https://docs.kernel.org/filesystems/ramfs-rootfs-initramfs.html>

systemd's root directory discovery documentation describes the handoff from the
initrd: the initrd prepares the root filesystem, then invokes the host's init
with the root directory. Kernel command-line parameters such as `root=` and
`rootfstype=` influence discovery.

Source:
<https://systemd.io/ROOTFS_DISCOVERY/>

This is why a rootfs builder that copies files but does not install a kernel and
initramfs cannot produce a bootable system. The kernel and initramfs are not
optional decorations; they are part of the boot contract.

### 8.2 QEMU machine and acceleration

QEMU's system emulation supports `q35` for x86 and `virt` for aarch64. Angius
already maps `GuestArch::X86_64` to `q35` and `GuestArch::Aarch64` to `virt`.

TCG is QEMU's portable dynamic translator and does not require hardware
virtualization. KVM requires host support and matching CPU virtualization. The
current Angius backend selects `tcg` or `kvm` from `ExecutionPreference` and
uses `-cpu max` for TCG and `-cpu host` for KVM. That is the right shape.

Sources:

- <https://www.qemu.org/docs/master/system/introduction.html>
- <https://www.qemu.org/docs/master/system/qemu-manpage.html>
- <https://www.qemu.org/docs/master/system/target-i386.html>
- <https://www.qemu.org/docs/master/system/arm/virt.html>

### 8.3 Direct kernel boot

QEMU can boot a kernel directly:

```text
-kernel <linux> -initrd <initrd> -append "<cmdline>"
```

The QEMU manual documents `-kernel`, `-append`, and `-initrd`. This is the
cleanest way to pass a Debian preseed command line without remastering the ISO.

Source:
<https://www.qemu.org/docs/master/system/qemu-manpage.html>

### 8.4 ISO boot

QEMU attaches an ISO with `-cdrom` (or a `-drive` with `media=cdrom`) and uses
`-boot order=d` to boot it first. The QEMU manual documents the boot order
letters; on x86, `d` is the first CD-ROM and `c` is the first hard disk.

Source:
<https://www.qemu.org/docs/master/system/qemu-manpage.html>

This is exactly what Angius does today for `BootSource::Iso`. It is correct for
booting an installer, but it is not an installation lifecycle.

### 8.5 UEFI pflash

For UEFI, QEMU uses two pflash drives: a read-only firmware code image and a
writable variable store. Angius already emits:

```text
-drive if=pflash,format=raw,readonly=on,file=<code>
-drive if=pflash,format=raw,file=<vars>
```

The variable store must persist across the installer boot and the installed-disk
boot. If it lives in a runtime directory that `release()` deletes, UEFI boot
entries can disappear.

QEMU's manual documents `if=pflash` and `-pflash`.

Source:
<https://www.qemu.org/docs/master/system/qemu-manpage.html>

### 8.6 User-mode networking

QEMU user-mode networking provides a virtual network with a gateway at
`10.0.2.2` and a DNS proxy at `10.0.2.3`. A guest can reach host services
through `10.0.2.2`; Angius can therefore serve a preseed or `archinstall`
configuration from a loopback-bound host HTTP server without exposing it on the
host's external interfaces.

Source:
<https://www.qemu.org/docs/master/system/devices/net.html>

This is the right first transport for installer automation. It requires no tap
device and no host privileges. The server must bind to `127.0.0.1`, and the
guest URL must use `10.0.2.2`.

### 8.7 Serial console

QEMU's `-serial` can target a file, a Unix socket, a TCP socket, or stdio. A
file is output-only from Angius's perspective. A Unix socket is bidirectional
and lets Angius both capture output and send input.

The QEMU manual documents `-serial dev` and Unix character devices.

Source:
<https://www.qemu.org/docs/master/system/qemu-manpage.html>

The current Angius backend uses `-serial file:<runtime>/serial.log`. That must
become a bidirectional channel for installation. A practical design is:

```text
-chardev socket,id=serial0,path=<runtime>/serial.sock,server=on,wait=off
-serial chardev:serial0
```

Angius reads the socket, writes it to a log, and can send keystrokes or commands
when a provider requires it. For Debian preseed, input is usually unnecessary
after boot; for Arch ISO automation, it may be necessary.

### 8.8 `-no-reboot`

QEMU's `-no-reboot` exits instead of rebooting. That is useful for installation:
when the installer finishes and reboots, QEMU exits, and Angius can inspect the
exit status and then start a second QEMU process that boots the installed disk.

Source:
<https://www.qemu.org/docs/master/system/qemu-manpage.html>

## 9. Proposed Angius architecture

This section is a design proposal, not an implemented API. It preserves the
existing public surface and adds installation as a separate lifecycle.

### 9.1 Principles

1. **Distribution logic is data plus a small strategy, not a branch in
   `MachineManager`.**
2. **Use the distribution's own installer first.** Do not reimplement
   partitioning, package selection, kernel installation, or bootloader setup.
3. **Installation and runtime are separate lifecycles.** A running installer is
   not a running guest.
4. **Never claim success from installer exit alone.** Boot the installed disk.
5. **Fail closed on missing media, checksums, firmware, network, disk space, or
   bootloader support.**
6. **Do not run host-rootfs builders against the host.** Use an isolated builder
   VM or a mounted target disk.
7. **Do not put distribution knowledge into AvanT.**
8. **Keep every new contract versioned and explicit about unsupported fields.**

### 9.2 Module layout

The existing `src/guest.rs` can become a module directory without breaking the
public path `angius::guest::*`:

```text
src/guest/
  mod.rs                 re-exports the existing public types
  profile.rs             GuestOsProfile (v2 with installation fields)
  distribution/
    mod.rs               registry, DistributionId, ReleaseDescriptor
    debian.rs            Debian release data and preseed planner
    arch.rs              Arch release data and archinstall planner
    alpine.rs            Alpine release data (later)
  image/
    mod.rs               ImageSource, ImageVerifier, cache policy
  install/
    mod.rs               InstallPlan, InstallRequest, InstallSession
    state.rs             installation state machine
    strategy.rs          InstallStrategy
    debian.rs            Debian installer strategy
    arch.rs              Arch installer strategy
  boot/
    mod.rs               BootPlan, firmware/bootloader validation
    verify.rs            post-install boot verification
  first_boot.rs          optional first-boot seed contract
```

`src/lib.rs` keeps `pub mod guest;`. Existing imports such as
`angius::guest::GuestOsProfile` and `angius::guest::GuestManager` continue to
work through re-exports.

The QEMU backend can be split without changing its public type:

```text
src/backend/qemu/
  mod.rs                 discovery, probe, process, QMP
  command.rs             common command construction
  install.rs             installer-media command construction
  boot.rs                installed-disk command construction
```

This is a refactor, not a rewrite. The existing `QemuBackend` and
`QemuRunningMachine` names stay.

### 9.3 Contracts

New contracts should be versioned and separate from `angius.machine/v1`:

| Contract | Purpose |
| --- | --- |
| `angius.distribution/v1` | Release catalog entry: family, version, architectures, media, firmware, bootloader, minimums, automation format |
| `angius.install-plan/v1` | Fully resolved installation plan: media, disk layout, firmware, network, preseed/archinstall config, serial, timeouts |
| `angius.install-result/v1` | Installer exit, duration, logs, disk identity, verification state, errors |
| `angius.boot-plan/v1` | Installed-disk boot: firmware, bootloader, kernel/initrd expectation, serial, verification marker |
| `angius.first-boot/v1` | Optional first-boot seed: hostname, users/SSH keys, network, marker |

`angius.guest/v1` should not silently change meaning. If installation fields are
added to `GuestOsProfile`, either:

- add optional fields with `#[serde(default)]` and keep `v1` backward
  compatible for old documents; or
- introduce `angius.guest/v2` and keep a `v1` parser.

Given `deny_unknown_fields`, a new Angius reading an old `v1` document is fine
with defaults, but an old Angius reading a new document will fail. A `v2` bump
is the cleaner choice when the meaning changes.

### 9.4 Distribution descriptor

A release descriptor should be data, not code:

```text
DistributionRelease {
  id: "debian-13.8.0-amd64",
  family: Debian,
  version: "13.8.0",
  architecture: X86_64,
  installer: DebianInstaller { automation: Preseed },
  firmware: BiosOrUefi,
  bootloader: Grub,
  minimum_memory_bytes: 512 MiB,
  minimum_disk_bytes: 4 GiB,
  recommended_disk_bytes: 8 GiB,
  serial: SerialConsole { device: "ttyS0", baud: 115200 },
  package_source: NetworkOrIso,
  media: [NetinstIso, NetbootKernelInitrd, CompleteIso],
  checksums: ...
}
```

Arch:

```text
DistributionRelease {
  id: "arch-2026.12.01-x86_64",
  family: Arch,
  version: "2026.12.01",
  architecture: X86_64,
  installer: ArchIso { automation: ArchinstallJson },
  firmware: UefiPreferred,
  bootloader: SystemdBootForUefiOrGrubForBios,
  minimum_memory_bytes: 512 MiB,
  minimum_disk_bytes: 8 GiB,
  recommended_disk_bytes: 32 GiB,
  serial: SerialConsole { device: "ttyS0", baud: 115200 },
  package_source: Network,
  media: [Iso, BootstrapTarball],
  checksums: ...
}
```

The values are policy, not universal truth. They must be reviewed per release.

### 9.5 Installation state machine

Installation should have its own state, separate from `MachineState`:

```text
Defined
  -> Planned
  -> MediaVerified
  -> InstallerRunning
  -> InstallerExited
  -> InstalledUnverified
  -> BootVerified
  -> Ready
```

Failure and cancellation can occur from any active state:

```text
Failed
Cancelled
```

`InstalledUnverified` is a first-class state. It means the installer exited
successfully and the disk contains an installation, but Angius has not booted
it. `Ready` means the installed disk booted and produced the expected marker.

Do not add `Ready` to `MachineState`; keep the runtime state machine for the
QEMU process. A `MachineManager` can hold an `Option<InstallSession>` and expose
installation status separately.

### 9.6 Strategy interface

Keep the interface small:

```rust
trait DistributionProvider {
    fn release(&self) -> &DistributionRelease;
    fn validate(&self, machine: &MachineConfig) -> Result<(), InstallError>;
    fn plan(&self, request: &InstallRequest) -> Result<InstallPlan, InstallError>;
    fn install_command(&self, plan: &InstallPlan) -> Result<CommandSpec, InstallError>;
    fn boot_plan(&self, plan: &InstallPlan) -> Result<BootPlan, InstallError>;
}
```

`InstallStrategy` can be an enum for the first release:

```rust
enum InstallStrategy {
    InstallerMedia,
    Builder,
}
```

Do not build a dynamic plugin system. Two providers and two strategies are
enough to prove the architecture.

### 9.7 QEMU command changes

The current `StartRequest` has one `disk_path` and one `config`. Installation
needs a richer request:

```text
InstallRequest {
  machine: MachineConfig,
  release: DistributionRelease,
  disk: DiskSpec,
  media: InstallMedia,
  network: NetworkConfig,
  firmware: FirmwareConfig,
  serial: SerialPlan,
  automation: AutomationDocument,
  timeout: Duration,
}
```

`InstallMedia` should distinguish:

```text
Iso { path, sha256 }
KernelInitrd { kernel, initrd, cmdline, package_media: Option<PathBuf> }
```

The installer command builder emits:

- `-machine q35|virt,accel=tcg|kvm`;
- `-cpu max|host`;
- `-smp` and `-m`;
- the target disk as virtio;
- `-cdrom` for an ISO package source;
- `-kernel`, `-initrd`, `-append` for a direct installer kernel;
- `-boot order=d,menu=off` for installer media;
- `-netdev user` and `virtio-net-pci` when the installer needs network;
- a bidirectional serial chardev;
- QMP on a private Unix socket;
- UEFI pflash with a persistent variable store;
- `-no-reboot`.

The installed-disk command builder emits:

- the same machine, CPU, memory, disk, firmware, and serial settings;
- no installer ISO;
- no `-kernel`/`-initrd`/`-append` unless the caller explicitly requests a
  direct kernel boot;
- `-boot order=c,menu=off`.

The two builders must share code. Do not duplicate the entire QEMU command.

### 9.8 Debian strategy

Preferred first path:

1. Resolve the Debian release and media.
2. Download or use a local netinst ISO and netboot `linux`/`initrd.gz`.
3. Verify each artifact against the official SHA-256 list.
4. Create the target disk and a persistent UEFI variable store if needed.
5. Start a loopback HTTP server for the generated preseed file.
6. Start QEMU with the netboot kernel/initrd, `-append` preseed parameters, the
   ISO as `-cdrom`, user networking, and a serial socket.
7. Wait for the installer to exit. `-no-reboot` makes QEMU exit on reboot.
8. Check the installer log and the late-command marker.
9. Start a second QEMU process that boots the installed disk only.
10. Wait for a boot marker or a login prompt on the serial console.
11. Report `BootVerified` or `InstalledUnverified` with the captured logs.

A generated preseed should be explicit about:

- disk device (`/dev/vda` for virtio);
- partitioning recipe and ESP/BIOS boot partition;
- root filesystem;
- hostname and locale;
- root/user credentials or SSH keys;
- package selection;
- bootloader device;
- serial console;
- late-command marker.

Do not put plaintext passwords in logs. Prefer `*-password-crypted` or an SSH
key. If a password must be used, treat the preseed file as a secret, serve it
only on loopback, and delete it after the install.

### 9.9 Arch strategy

Preferred first path:

1. Resolve the Arch release and ISO.
2. Verify the ISO SHA-256 and, if enabled, the PGP signature.
3. Create the target disk and persistent UEFI variable store.
4. Start the official ISO with a serial console.
5. Boot the live environment, passing `console=ttyS0,115200` at the boot menu.
6. Serve an `archinstall` JSON configuration and credentials file over
   loopback HTTP.
7. Run `archinstall --config ... --creds ...` over the serial console.
8. Wait for `archinstall` to finish and QEMU to exit.
9. Boot the installed disk only.
10. Wait for the boot marker.

This path is more fragile than Debian because it depends on boot-menu keystrokes
and on the `archinstall` version in the ISO. Mark it experimental until it has
been run repeatedly on both UEFI and BIOS.

A production Arch path should use a small archiso remaster that embeds the
configuration and runs it automatically, or a builder VM with the bootstrap
tarball. Those are later phases.

### 9.10 Boot verification and first boot

Installation is not complete until the installed disk boots without the
installer media.

A minimal verification marker can be a systemd unit installed by the preseed or
`archinstall` configuration:

```ini
[Unit]
Description=Angius guest ready marker
After=multi-user.target

[Service]
Type=oneshot
ExecStart=/bin/sh -c 'echo ANGIUS_GUEST_READY=1 > /dev/ttyS0'
RemainAfterExit=yes

[Install]
WantedBy=multi-user.target
```

Angius waits for `ANGIUS_GUEST_READY=1` on the serial socket. This is stronger
than waiting for a login prompt, which can appear even when the system is not
fully configured.

For first-boot configuration, two options are viable:

- **Installer-time configuration.** Preseed or `archinstall` creates the user,
  installs the SSH key, and enables the network. Simpler, but secrets are in the
  installer configuration.
- **First-boot seed.** Attach a small seed image (NoCloud/ConfigDrive style) and
  have a guest service apply hostname, users, SSH keys, and network. More
  flexible, but requires a guest package and a documented seed format.

Start with installer-time configuration. Add a first-boot seed only when there
is a concrete need.

### 9.11 Error handling and recovery

Installation is destructive. The design must make failure explicit:

- Install into a dedicated disk path; never the host root disk.
- Refuse symlinks, block devices, and special files as disk destinations.
- Refuse overwrite unless the caller explicitly requests it.
- Keep the installer log and QEMU stderr log.
- Keep the disk on failure for diagnosis, but mark it `Failed`, not `Ready`.
- Remove temporary preseed/credentials files after use.
- Do not delete a persistent UEFI variable store on `release()` unless the
  caller explicitly asks to discard the machine.
- If the installer times out, stop QEMU and report `TimedOut`.
- If the installed disk does not boot, report `InstalledUnverified` with the
  serial log path.

A future snapshot/rollback feature can use qcow2 snapshots, but it is not part
of the first implementation.

### 9.12 Security boundaries

- The installer runs inside the guest; Angius does not execute guest package
  scripts on the host.
- `debootstrap`/`pacstrap` must not run against the host root filesystem. If
  used, run them in an isolated builder VM or an explicitly mounted target.
- Verify official media with SHA-256 and, where available, OpenPGP.
- Do not fetch "latest" without pinning a release and checksum.
- Serve preseed/archinstall files on `127.0.0.1` only.
- Do not expose QMP or serial sockets over TCP.
- Do not log passwords, private keys, or credential files.
- Do not claim a platform or firmware mode was verified unless it was actually
  booted in that mode.

## 10. Test plan

### 10.1 Unit tests

No QEMU required:

- release catalog parsing and version validation;
- Debian preseed generation, including disk device and serial placement;
- Arch `archinstall` configuration generation and URL selection;
- Windows `Autounattend.xml` generation, including disk layout and driver paths;
- Windows edition requirements (Server 2025 vs Windows 11) and TPM/Secure Boot
  validation;
- macOS guest rejection on Linux hosts;
- firmware/bootloader compatibility (Arch UEFI vs BIOS, Windows UEFI);
- disk minimum enforcement per distribution and edition;
- network requirement for netinst/archinstall/Windows setup;
- image checksum mismatch and missing artifact;
- installation state transitions, including invalid transitions;
- QEMU install command contains the expected kernel/initrd/append/cdrom;
- QEMU boot command contains no installer media;
- QEMU Windows command contains the vTPM and OVMF Secure Boot devices when
  required;
- persistent UEFI variable path is outside the disposable runtime directory;
- serial socket path and log path;
- error mapping for timeout, cancellation, and installer failure.

### 10.2 Integration tests

These require QEMU and official media. They must be `#[ignore]` or gated by
explicit environment variables, and they must fail rather than silently skip
when the gate is enabled.

Minimum matrix:

| Test | Firmware | Expected |
| --- | --- | --- |
| Debian 13 amd64 netinst + preseed | BIOS | install, reboot, boot marker |
| Debian 13 amd64 netinst + preseed | UEFI/OVMF | install, reboot, boot marker |
| Arch 2026.12.01 amd64 + archinstall | UEFI/OVMF | install, reboot, boot marker |
| Arch 2026.12.01 amd64 + archinstall | BIOS/GRUB | install, reboot, boot marker |
| Windows Server 2025 Server Core + Autounattend | UEFI/OVMF | install, reboot, boot marker |
| Windows 11 Enterprise + Autounattend + vTPM | UEFI/Secure Boot | install, reboot, boot marker |
| Debian 13 arm64 netinst | UEFI/edk2 | only if QEMU and firmware are available |
| Alpine ISO boot | BIOS/UEFI | existing smoke test, not an install |
| macOS guest request on Linux | n/a | rejected before QEMU starts |

Negative tests:

- wrong SHA-256;
- missing ISO/kernel/initrd;
- disk smaller than the distribution minimum;
- Arch with BIOS but no BIOS-compatible bootloader;
- Arch with UEFI but no OVMF variable store;
- Debian netinst with networking disabled;
- Windows 11 without vTPM;
- Windows 11 without Secure Boot-capable OVMF;
- Windows disk smaller than the edition minimum;
- Windows virtio disk without the storage driver;
- macOS guest on Linux;
- installer timeout;
- disk full during install;
- boot marker never appears;
- cancellation during install.

### 10.3 CI policy

- Normal `cargo test` must not require QEMU.
- Integration tests are opt-in through environment variables and are marked
  ignored by default.
- Do not report an ignored test as a pass. The test output must show `ignored`.
- An opted-in test must fail when its prerequisites are missing; it must not
  return early with a success status.
- TCG is acceptable for correctness tests but is slow; set generous timeouts
  and avoid running the full matrix on every pull request.
- KVM may be used when available, but tests must not require it.
- Record the QEMU version, firmware version, ISO checksum, and architecture in
  the test output.
- Do not claim macOS or Windows host support for installation until those paths
  are actually executed.

## 11. Roadmap

### Phase 0: contracts and catalog

- Add versioned distribution/install/boot contracts.
- Add Debian and Arch release descriptors with pinned checksums.
- Add unit tests for descriptor validation and plan generation.
- No QEMU changes.

### Phase 1: QEMU installation plumbing

- Add bidirectional serial chardev.
- Split installer-media and installed-disk command construction.
- Add persistent UEFI variable store handling.
- Add `InstallRequest`/`InstallSession` state machine.
- Add tests for command generation and state transitions.

### Phase 2: Debian

- Implement preseed generation.
- Implement netboot kernel/initrd + ISO + preseed command.
- Implement installer timeout and log capture.
- Implement installed-disk boot and marker verification.
- Run BIOS and UEFI integration tests on x86_64.

### Phase 3: Arch

- Implement `archinstall` config/credentials generation.
- Implement serial boot-menu automation or an archiso remaster.
- Implement installed-disk boot and marker verification.
- Run UEFI and BIOS integration tests on x86_64.
- Mark the path experimental until repeatable.

### Phase 4: first boot and recovery

- Add installer-time user/SSH-key configuration.
- Add optional first-boot seed contract.
- Add cancellation, retry, and failure diagnostics.
- Add persistent UEFI variable lifecycle tests.

### Phase 4b: Windows Server 2025

- Add Windows Server 2025 evaluation media descriptor and checksum.
- Generate `Autounattend.xml` for Server Core with GPT/UEFI.
- Inject `vioscsi`/`viostor` and `NetKVM` through `DriverPaths`.
- Add 4 GB RAM and 64 GB disk minimums.
- Verify installed-disk boot and marker.
- Keep Windows 11 client out of this phase.

### Phase 4c: Windows 11

- Add Windows 11 Enterprise evaluation media descriptor.
- Add vTPM (`swtpm`) and Secure Boot OVMF.
- Add 8 GB RAM and 64–128 GB disk defaults.
- Add OOBE answer file and marker.
- Treat as experimental until the exact ISO and edition are verified.
- Do not bypass TPM/Secure Boot/CPU checks.

### Phase 5: broader support

- Add Alpine provider.
- Add arm64 installation tests where QEMU/edk2 are available.
- Consider `debootstrap`/`pacstrap` builder backends in isolated builder VMs.
- Consider official cloud images as a separate fast-provisioning path.
- Revisit Secure Boot only when there is a tested signing and enrollment plan.
- Consider a macOS host port (QEMU/HVF) only as a separate verified project.
- Do not add a macOS guest path on Linux; Apple's license and boot chain rule it
  out.

## 12. Unsupported or incomplete capabilities

This study does not claim:

- that any Debian, Arch, Windows, or macOS installation has been run on this
  host;
- that x86_64 BIOS, x86_64 UEFI, arm64, Windows, or macOS installation is
  verified;
- that Arch `archinstall` JSON is stable across releases;
- that Arch ISO automation is reliable without remastering or keystroke
  automation;
- that Secure Boot works;
- that QEMU's vTPM emulator is available or tested on this host;
- that Windows Server 2025 or Windows 11 boots under Angius;
- that macOS can run as an Angius guest on Linux, or that a macOS
  Virtualization.framework backend exists;
- that a desktop environment or guest session manager exists;
- that a guest-visible GPU exists (Angius rejects `VirtioGpu` and physical GPU
  passthrough);
- that cloud-init or a first-boot seed is implemented;
- that `debootstrap` or `pacstrap` can safely run against the host root;
- that disk snapshots, rollback, or image deduplication exist;
- that macOS or Windows hosts can run the installation path;
- that AvanT can install a guest OS or verify a bootloader.

## 13. How Angius should consume AvanT during this work

No new AvanT C ABI function is required for Linux, Windows, or macOS guest
installation. AvanT models artificial hardware, not operating-system
provisioning.

Angius should continue to use AvanT for:

- host capability discovery;
- AHNR machine validation;
- AHNR build and capacity reports;
- software-GPU and CPU execution capability checks;
- the artificial-versus-backed capacity distinction.

Angius should not use AvanT for:

- partitioning;
- package installation;
- bootloader installation;
- guest OS configuration;
- boot verification;
- distribution media management.

The current `AhrDocument::from_machine` mapping is sufficient for machine
validation. Its `storage` entry currently uses `backing: "none"` and
`required: false`, which is honest for the artificial-hardware model but means
AvanT does not validate the guest disk. Angius must validate the disk itself.

If a future Angius feature needs AvanT to model a guest-visible device or a
backed storage resource, that is a separate AvanT contract change with its own
version and tests. Do not stretch the current AHR schema to mean something it
does not mean.

## 14. Recommended first implementation

If only one path can be built first, build Debian 13 amd64 with preseed:

- official netinst ISO + netboot `linux`/`initrd.gz`;
- SHA-256 verification against Debian's installer tree;
- QEMU `q35`, TCG, virtio disk, user networking;
- preseed served on `127.0.0.1`, fetched by the guest at `10.0.2.2`;
- bidirectional serial socket;
- persistent OVMF variable store for UEFI, or BIOS for the first test;
- `-no-reboot` and a second boot of the installed disk;
- `ANGIUS_GUEST_READY=1` marker;
- `InstalledUnverified` until the marker is observed.

This path exercises the full architecture with the least distribution-specific
fragility. Arch can then reuse the same installation lifecycle with a different
provider and a different automation document.

## 15. macOS ecosystem

### 15.1 Legal boundary comes first

macOS is not a general-purpose guest operating system. Apple's macOS software
license agreement controls where macOS may run. The current agreement states:

> "The grants set forth in this License do not permit you to, and you agree not
> to, install, use or run the Apple Software on any non-Apple-branded computer,
> or to enable others to do so."

It also grants, for macOS obtained from the Mac App Store or an automatic
download:

> "to install, use and run up to two (2) additional copies or instances of the
> Apple Software ... within virtual operating system environments on each
> Apple-branded computer you own or control that is already running the Apple
> Software, for purposes of: (a) software development; (b) testing during
> software development; (c) using macOS Server; or (d) personal, non-commercial
> use."

Source:
<https://www.apple.com/legal/sla/docs/macOSTahoe.pdf>

Two consequences are decisive for Angius:

1. A macOS guest on a Linux or Windows host is outside Apple's license, even if
   a patched hypervisor can boot it. Angius must not ship, document, or test
   that path as a supported feature.
2. Even on a Mac, macOS guests are limited to two additional instances per
   Apple-branded host and to the listed purposes. A general multi-tenant or
   commercial hosting service is not covered by that grant. Apple's license
   also excludes service-bureau, time-sharing, terminal-sharing, and relay use
   of the virtualized copies.

This document is not legal advice. It is a statement of the vendor's published
terms, which are the relevant engineering constraint.

### 15.2 Apple's supported virtualization path

Apple's supported way to run macOS in a virtual machine is the Virtualization
framework, not QEMU. Apple describes the framework as:

> "high-level APIs for creating and managing virtual machines (VM) on Apple
> silicon and Intel-based Mac computers. Use this framework to boot and run
> macOS or Linux-based operating systems..."

Source:
<https://developer.apple.com/documentation/virtualization>

For macOS guests, Apple's sample is explicitly titled "Running macOS in a
virtual machine on Apple silicon." It uses:

- `VZMacOSRestoreImage` to obtain a macOS restore image (`.ipsw`);
- `VZMacOSInstaller` to install macOS from that restore image;
- `VZMacPlatformConfiguration`, `VZMacHardwareModel`, and
  `VZMacMachineIdentifier` for the virtual Mac identity;
- `VZMacAuxiliaryStorage` for boot configuration and NVRAM;
- a `VM.bundle` containing `Disk.img`, `AuxiliaryStorage`, `MachineIdentifier`,
  `HardwareModel`, and optionally `RestoreImage.ipsw`.

Sources:

- <https://developer.apple.com/documentation/virtualization/running-macos-in-a-virtual-machine-on-apple-silicon>
- <https://developer.apple.com/documentation/virtualization/vzmacosinstaller>

`VZMacOSInstaller` installs the OS. It does not provide a Linux-style
unattended installer, a serial console, or a `preseed`/`Autounattend.xml`
equivalent. The sample runs a graphical macOS VM and expects the user to
interact with the macOS Setup Assistant.

This is fundamentally different from Angius's current headless QEMU model. A
macOS backend would be a separate Apple-only implementation, not another
`GuestOsProfile`.

### 15.3 macOS boot chain

macOS does not use GRUB, systemd-boot, or a PC-style UEFI bootloader. On Apple
silicon, Apple documents the boot sequence as:

```text
Boot ROM
  -> LLB
  -> iBoot
  -> Boot Kernel Collection (and optional AuxKC)
  -> macOS kernel
```

The LocalPolicy controls Full, Reduced, or Permissive security. iBoot verifies
the boot objects and the signed system volume. On an Intel Mac with a T2 chip,
the T2 performs a secure boot, then the Intel CPU's UEFI firmware verifies
`Boot.efi`, which verifies the immutable kernel.

Sources:

- <https://support.apple.com/guide/security/boot-process-secac71d5623/web>
- <https://support.apple.com/guide/security/boot-process-sec5d0fab7c6/web>
- <https://support.apple.com/guide/security/boot-modes-sec10869885b/web>

There is no supported way to replace this chain with a Linux bootloader. A
macOS guest runs Apple's boot chain inside Apple's virtualization environment.

### 15.4 Installation media and automation

Apple's consumer installation media is created with `createinstallmedia` from a
downloaded `Install macOS ...app`:

```text
sudo /Applications/Install\ macOS\ Tahoe.app/Contents/Resources/createinstallmedia \
  --volume /Volumes/MyVolume
```

Source:
<https://support.apple.com/en-us/101578>

That produces a bootable installer for a Mac, not an ISO that Angius can attach
to a QEMU VM. Apple's VM path uses a restore image (`.ipsw`) instead.

Automation options are Apple-specific:

- `VZMacOSInstaller` installs from a restore image and reports progress.
- macOS Setup Assistant runs on first boot.
- For fleets, Apple's device management path is Automated Device Enrollment
  (ADE) and MDM, not a preseed file.
- There is no supported headless serial console for the macOS installer.

### 15.5 Angius implications

On a Linux host, macOS guests are **unsupported**. Angius must:

- reject a macOS guest profile with an explicit unsupported-platform error;
- not bundle, download, or link to patched macOS images or OpenCore
  workarounds;
- not claim macOS support from a QEMU command line that happens to boot;
- keep macOS out of the Linux installer provider registry.

On a macOS host, a future Apple-only backend could be considered, but it would
require:

- Apple silicon hardware running macOS;
- a signed app with the `com.apple.security.virtualization` entitlement;
- a Swift or Objective-C bridge from Rust (or a separate helper process);
- a graphical framebuffer/window, because macOS Setup Assistant is not a
  serial-console installer;
- a restore-image download and verification policy;
- explicit enforcement of Apple's two-VM limit and permitted-use terms;
- a licensing review before any distribution or hosting claim.

That is a separate product decision and a separate backend. It is not part of
the Linux/QEMU roadmap.

### 15.6 macOS as a host

QEMU supports macOS hosts through the Hypervisor.framework (`hvf`) accelerator
on x86 and Arm. QEMU's accelerator table lists `hvf` for macOS hosts, and TCG is
available as a fallback.

Sources:

- <https://www.qemu.org/docs/master/system/introduction.html>
- <https://wiki.qemu.org/Features/HVF>

A macOS host port of Angius is technically plausible for Linux and Windows
guests:

- Unix-domain QMP sockets work on macOS;
- QEMU can use `-accel hvf` for same-architecture guests;
- Homebrew or a signed QEMU build can provide `qemu-system-*`.

But Angius currently claims only Linux x86_64 runtime verification. macOS host
support would need its own build, process-control, path, and CI verification.
Do not infer it from the fact that macOS is Unix-like.

macOS guests on a macOS host are a different path: use Apple's Virtualization
framework, not QEMU, and accept the license limits above.

## 16. Windows ecosystem

### 16.1 Editions and lifecycle

Windows is a commercial, licensed operating system. Angius cannot redistribute
Windows media or bundle a Windows image. The caller must supply licensed media
or an official evaluation image.

At the time of this study:

- Windows 11 Enterprise, version 26H2, is offered as a 90-day evaluation.
- Windows Server 2025 is offered as a 180-day evaluation and must be activated
  over the internet within the first 10 days to avoid automatic shutdown.
- Windows 10 support ended on 2025-10-14. It is not a forward-looking target.

Sources:

- <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-11-enterprise>
- <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2025>
- <https://www.microsoft.com/en-us/windows/windows-11-specifications>
- <https://www.microsoft.com/en-us/licensing/product-licensing/windows>

Windows 11 Enterprise is licensed as an upgrade to Windows Pro, or through
Enterprise per-device/E3/E5 licensing. Remote virtualization scenarios may
require Windows VDA E3/E5. The exact rights depend on the customer's agreement.
Angius must not assume that a Windows license covers an arbitrary number of
VMs.

### 16.2 Hardware requirements

Windows 11 client minimums, from Microsoft's specification page:

- 1 GHz or faster processor with 2 or more cores on a supported 64-bit CPU;
- 4 GB RAM;
- 64 GB storage;
- UEFI firmware with Secure Boot capability;
- TPM version 2.0;
- DirectX 12 compatible graphics with WDDM 2.0;
- display larger than 9 inches diagonally at 720p;
- internet connectivity and a Microsoft account during initial setup for
  Windows 11 Home and Pro.

Source:
<https://www.microsoft.com/en-us/windows/windows-11-specifications>

Windows Server 2025 minimums are different:

- 1.4 GHz 64-bit processor with the required instruction sets;
- 2 GB RAM for Server Core, 2 GB for Desktop Experience (4 GB recommended);
- 32 GB storage absolute minimum for Server Core;
- UEFI 2.3.1c and Secure Boot only for scenarios/features that require them;
- TPM 2.0 and Secure Boot required for Secured-core server features, not for
  every base installation;
- a VM configured with the absolute minimum 1 core and 1,024 MB RAM fails
  installation; allocate at least 1,280 MB for setup.

Source:
<https://learn.microsoft.com/en-us/windows-server/get-started/hardware-requirements>

For Angius, the practical defaults should be much higher than the minimums:
4 GB RAM and 64 GB disk for Windows Server Core, 8 GB RAM and 64–128 GB disk
for Windows 11. A 64 MiB disk is not a Windows disk.

### 16.3 Installation media and licensing

The official installation path is Windows Setup from a licensed ISO or an
official evaluation ISO. Windows Setup is a graphical installer, but it can be
driven non-interactively with an answer file.

Angius must not:

- download Windows media from unofficial sources;
- bundle `install.wim`/`install.esd` in the repository;
- bypass TPM, Secure Boot, or supported-CPU checks with registry hacks;
- claim that an evaluation image is a permanent licensed installation;
- activate Windows with a key that the caller did not provide.

The caller supplies the ISO, its checksum, the product key or evaluation
status, and the acceptance of Microsoft's license terms.

### 16.4 Unattended installation

Windows Setup discovers an answer file named `Autounattend.xml` on removable
read/write or read-only media at the root of the drive. The search order and
configuration passes are documented by Microsoft:

- `windowsPE`: WinPE setup, disk partitioning, image selection, driver
  injection;
- `offlineServicing`: offline image servicing;
- `specialize`: machine-specific configuration;
- `oobeSystem`: Windows Welcome/OOBE configuration;
- `auditSystem` and `auditUser`: audit mode only.

Sources:

- <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/windows-setup-automation-overview?view=windows-11>
- <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/automate-windows-setup?view=windows-11>
- <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/how-configuration-passes-work?view=windows-11>

A practical Angius plan:

1. Attach the Windows ISO as a CD-ROM.
2. Attach a small FAT image or ISO containing `Autounattend.xml` at its root.
3. In `windowsPE`, partition the target disk (GPT + EFI system partition +
   Windows partition), select the image, and inject virtio drivers.
4. In `specialize`, set the computer name, time zone, and other machine
   settings.
5. In `oobeSystem`, create the local administrator or requested user, set the
   password or autologon, and suppress interactive OOBE where the edition
   permits it.
6. Use `FirstLogonCommands` or `SetupComplete.cmd` to write the Angius boot
   marker to a serial port or a file that Angius can observe.
7. Let Windows Setup reboot. With QEMU `-no-reboot`, QEMU exits; then boot the
   installed disk.

Windows 11 Home and Pro require internet and a Microsoft account during initial
setup. An answer file can create a local account in many enterprise scenarios,
but Angius must not promise to bypass Microsoft's consumer OOBE requirements.
Windows Server is the cleaner first target because Server Core has no consumer
OOBE and no Microsoft-account requirement.

### 16.5 Virtio drivers

A default Windows ISO does not contain virtio storage or network drivers. If
Angius uses virtio-blk or virtio-scsi for the system disk, Windows Setup will
not see the disk until the driver is injected.

The `virtio-win` project provides the Windows guest drivers, including:

- `viostor` for virtio-blk;
- `vioscsi` for virtio-scsi;
- `NetKVM` for virtio-net;
- `Balloon` for memory ballooning;
- `viorng` for virtio-rng;
- `viogpu` for virtio-gpu;
- `vioserial`, `vioinput`, `viofs`, and others.

Sources:

- <https://github.com/virtio-win/kvm-guest-drivers-windows>
- <https://virtio-win.github.io>

Inject the boot-critical storage driver during `windowsPE` with
`Microsoft-Windows-PnpCustomizationsWinPE` and `DriverPaths`:

```xml
<settings pass="windowsPE">
  <component name="Microsoft-Windows-PnpCustomizationsWinPE"
             processorArchitecture="amd64"
             publicKeyToken="31bf3856ad364e35"
             language="neutral"
             versionScope="nonSxS"
             xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State"
             xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
    <DriverPaths>
      <PathAndCredentials wcm:action="add" wcm:keyValue="1">
        <Path>E:\viostor\w11\amd64</Path>
      </PathAndCredentials>
    </DriverPaths>
  </component>
</settings>
```

Source:
<https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/add-device-drivers-to-windows-during-windows-setup?view=windows-11>

The exact driver path depends on the Windows version (`w10`, `w11`, `2k22`,
`2k25`) and architecture. Angius must validate the path against the supplied
`virtio-win` ISO and the Windows edition.

If driver injection is not implemented, the fallback is an emulated storage
controller that Windows Setup already understands (AHCI/SATA). That is slower
and less faithful to the artificial-hardware model, but it can bootstrap the
first Windows installation. Do not silently switch to emulation without
reporting it.

### 16.6 TPM 2.0 and Secure Boot

Windows 11 requires TPM 2.0 and UEFI Secure Boot capability. QEMU can provide a
virtual TPM through a TPM emulator such as `swtpm`:

```text
-chardev socket,id=chrtpm,path=/run/angius/swtpm.sock
-tpmdev emulator,id=tpm0,chardev=chrtpm
-device tpm-tis,tpmdev=tpm0
```

QEMU's documentation notes that the TPM emulator backend is Linux-host only and
uses a Unix-domain-socket chardev.

Source:
<https://www.qemu.org/docs/master/system/invocation.html>

Secure Boot requires an OVMF build with Secure Boot support and a writable
variable store. The variable store must persist across the installer boot and
the installed-disk boot.

Consequences:

- On Linux hosts, Angius can provide vTPM and OVMF Secure Boot for Windows 11.
- On Windows hosts, QEMU's TPM emulator backend is not available in the same
  way; a Windows host port needs a different TPM solution.
- On macOS hosts, QEMU's TPM emulator backend is not the supported Apple path.
- Windows Server 2025 can install without TPM/Secure Boot, but loses
  Secured-core features. Windows 11 client should not be installed with those
  requirements bypassed.

### 16.7 Windows boot process

The Windows boot sequence is:

```text
UEFI firmware
  -> \EFI\Microsoft\Boot\bootmgfw.efi (Windows Boot Manager)
  -> BCD store
  -> \Windows\System32\winload.efi
  -> ntoskrnl.exe
  -> SMSS.exe
  -> Winlogon / user session
```

On BIOS/MBR systems, the equivalent path is `bootmgr` and `winload.exe`.

Sources:

- <https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/windows-boot-issues-troubleshooting>
- <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/bcd-system-store-settings-for-uefi?view=windows-11>

`bcdboot` creates the boot files and BCD store:

```text
bcdboot C:\Windows /s S: /f UEFI
```

The `/f` option accepts `UEFI`, `BIOS`, or `ALL`; `/s` identifies the system
partition.

Source:
<https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/bcdboot-command-line-options-techref-di?view=windows-11>

Windows Setup normally runs `bcdboot` for the installed system. Angius should
not hand-build a BCD store unless it is repairing a failed installation.

### 16.8 Headless and automation constraints

Windows Setup is graphical. Unlike Debian's installer, it does not provide a
text serial-console frontend. A headless Angius installation therefore needs:

- `Autounattend.xml` to answer every required prompt;
- a display device that Windows can initialize, even if QEMU uses
  `-display none`;
- a deterministic disk layout and driver injection;
- a marker written by `FirstLogonCommands`, `SetupComplete.cmd`, or a
  post-install service;
- a timeout and log capture strategy (Windows Setup logs under
  `C:\Windows\Panther` and `C:\Windows\System32\Sysprep\Panther`).

Windows Server Core is the best first Windows target because it has no desktop
and no consumer OOBE. Windows 11 client is a later target because it adds TPM,
Secure Boot, supported-CPU, Microsoft-account, and OOBE constraints.

### 16.9 Angius Windows strategy

Recommended order:

1. **Windows Server 2025 Evaluation, Server Core, UEFI.** Use an official ISO,
   `Autounattend.xml`, virtio-scsi or virtio-blk with injected `vioscsi`/
   `viostor`, `NetKVM`, 4 GB RAM, 64 GB disk, and a local Administrator
   password. Verify the installed disk boots and writes a marker.
2. **Windows Server 2025 with Desktop Experience.** Same automation, larger
   disk, graphical framebuffer.
3. **Windows 11 Enterprise Evaluation.** Add vTPM, Secure Boot OVMF, 8 GB RAM,
   64–128 GB disk, supported CPU model, and an OOBE answer file. Treat as
   experimental until the exact edition and ISO are verified.
4. **Licensed Windows media.** Only with caller-supplied media and keys.

Do not implement a registry bypass for TPM/Secure Boot/CPU checks. Do not claim
Windows 11 support from a Windows Server boot.

### 16.10 Windows as a host

QEMU supports Windows hosts through the Windows Hypervisor Platform (`whpx`) on
x86_64 and arm64. WHPX requires the Windows Hypervisor Platform feature to be
installed, and QEMU documents minimum Windows versions for each architecture.

Source:
<https://www.qemu.org/docs/master/system/whpx.html>

Angius's current QMP transport is a Unix-domain socket. That path is not
verified on Windows, so a Windows host port needs:

- a QMP transport that works on the supported Windows build (a verified
  Unix-socket build, a named pipe, or authenticated TCP);
- process creation and signal handling that match Windows;
- path handling for disks, ISOs, and firmware;
- WHPX detection and reporting;
- a Windows CI runner with QEMU and WHPX enabled.

None of that is implemented or verified. Windows host support must remain
"unsupported" until it is.

## 17. Host platform implications

Angius is a Rust library that drives QEMU. The host platform determines the
accelerator, QMP transport, firmware paths, and process control.

| Host | Accelerator | QMP transport | Angius status |
| --- | --- | --- | --- |
| Linux x86_64 | KVM or TCG | Unix socket | Runtime-verified |
| Linux aarch64 | KVM or TCG | Unix socket | Code path present; not runtime-verified |
| macOS x86_64 | HVF or TCG | Unix socket | Not supported/verified |
| macOS arm64 | HVF or TCG | Unix socket | Not supported/verified |
| Windows x86_64 | WHPX or TCG | Unix socket not suitable | Not supported/verified |
| Windows arm64 | WHPX or TCG | Unix socket not suitable | Not supported/verified |

QEMU's accelerator table is the authoritative mapping:

- KVM: Linux;
- HVF: macOS;
- WHPX: Windows;
- TCG: Linux, other POSIX, Windows, macOS.

Source:
<https://www.qemu.org/docs/master/system/introduction.html>

Guest support is a separate axis:

| Guest | Linux host | macOS host | Windows host |
| --- | --- | --- | --- |
| Linux | QEMU/KVM or TCG | QEMU/HVF or TCG | QEMU/WHPX or TCG |
| Windows | QEMU/KVM or TCG + vTPM/Secure Boot | QEMU/HVF or TCG; vTPM path not established | QEMU/WHPX or TCG; nested virtualization constraints |
| macOS | Unsupported by Apple license and Apple backend | Apple Virtualization framework only; current macOS guest sample targets Apple silicon; license limits | Unsupported by Apple license and Apple backend |

Do not conflate "QEMU can execute the guest architecture" with "Angius supports
the guest ecosystem." The guest OS licensing, firmware, drivers, and automation
must also be supported.

## 18. Cross-ecosystem support matrix

| Ecosystem | Install automation | Boot firmware | Licensing | Angius target status |
| --- | --- | --- | --- | --- |
| Debian 13 | preseed | BIOS or UEFI/GRUB | Free | First implementation target |
| Arch Linux | `archinstall` JSON or scripted live ISO | UEFI/systemd-boot or BIOS/GRUB | Free | Experimental after Debian |
| Alpine | `setup-alpine` / `setup-disk` | BIOS or UEFI | Free | Smoke guest only; later provider |
| Windows Server 2025 | `Autounattend.xml` | UEFI + optional TPM/Secure Boot | Commercial/evaluation | First Windows target |
| Windows 11 | `Autounattend.xml` + OOBE | UEFI + TPM 2.0 + Secure Boot | Commercial/evaluation | Later, experimental |
| macOS | Apple restore image + Setup Assistant/MDM | Apple boot chain | Apple license, Apple hardware only | Unsupported on Linux; separate Apple backend only |

Updated roadmap relative to Section 11:

- Phase 2 remains Debian first.
- Phase 3 remains Arch, marked experimental until repeatable.
- Add Phase 4b: Windows Server 2025 Server Core evaluation.
- Add Phase 4c: Windows 11 Enterprise evaluation with vTPM/Secure Boot.
- Do not add a macOS phase to the Linux/QEMU roadmap. A macOS backend requires
  an Apple-silicon host, Virtualization.framework, code signing, and a licensing
  review; it is a separate project decision.
- Host ports (macOS/HVF, Windows/WHPX) are separate from guest support and must
  be verified independently.

## 19. References

### Debian

- Debian 13 installation guide, hardware requirements:
  <https://www.debian.org/releases/trixie/amd64/ch03s04.en.html>
- Debian installation guide, boot methods:
  <https://www.debian.org/releases/trixie/amd64/ch04s04.en.html>
- Debian installation guide, automatic installation:
  <https://www.debian.org/releases/trixie/amd64/ch04s06.en.html>
- Debian installation guide, boot parameters and serial console:
  <https://www.debian.org/releases/trixie/amd64/ch05s03.en.html>
- Debian installation guide, partitioning:
  <https://www.debian.org/releases/trixie/amd64/ch06s03.en.html>
- Debian installation guide, bootloader:
  <https://www.debian.org/releases/trixie/amd64/ch06s03.en.html#boot-loader>
- Debian installation guide, preseed:
  <https://www.debian.org/releases/trixie/amd64/apbs02.en.html>
- Debian installation guide, preseed contents:
  <https://www.debian.org/releases/trixie/amd64/apbs04.en.html>
- Debian installation guide, advanced preseed and `late_command`:
  <https://www.debian.org/releases/trixie/amd64/apbs05.en.html>
- Debian installation guide, installing from a Unix/Linux system:
  <https://www.debian.org/releases/trixie/amd64/apds03.en.html>
- Debian netinst media:
  <https://www.debian.org/CD/netinst/>
- Debian amd64 ISO directory and checksums:
  <https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/>
- Debian installer amd64 tree and checksums:
  <https://deb.debian.org/debian/dists/trixie/main/installer-amd64/current/images/>
- Debian installer team:
  <https://salsa.debian.org/installer-team/d-i>
- Debian Installer component list:
  <https://salsa.debian.org/installer-team/d-i/-/raw/master/.mrconfig>
- `base-installer` README:
  <https://salsa.debian.org/installer-team/base-installer/-/raw/master/README>
- `debootstrap`:
  <https://salsa.debian.org/installer-team/debootstrap>
- `debootstrap` README:
  <https://salsa.debian.org/installer-team/debootstrap/-/raw/master/README>
- Debian preseed wiki:
  <https://wiki.debian.org/DebianInstaller/Preseed>
- Debian CD verification:
  <https://www.debian.org/CD/verify.en.html>
- Debian cloud images:
  <https://cloud.debian.org/images/cloud/trixie/latest/>

### Arch Linux

- Arch download page:
  <https://archlinux.org/download/>
- Arch 2026.12.01 release:
  <https://archlinux.org/releng/releases/2026.12.01/>
- Arch ISO mirror:
  <https://geo.mirror.pkgbuild.com/iso/2026.12.01/>
- Arch installation guide:
  <https://wiki.archlinux.org/title/Installation_guide>
- Arch install from existing Linux:
  <https://wiki.archlinux.org/title/Install_Arch_Linux_from_existing_Linux>
- Arch boot process:
  <https://wiki.archlinux.org/title/Arch_boot_process>
- systemd-boot:
  <https://wiki.archlinux.org/title/Systemd-boot>
- GRUB:
  <https://wiki.archlinux.org/title/GRUB>
- Archiso:
  <https://wiki.archlinux.org/title/Archiso>
- archinstall:
  <https://wiki.archlinux.org/title/Archinstall>
- archinstall source and README:
  <https://github.com/archlinux/archinstall>
- arch-install-scripts:
  <https://gitlab.archlinux.org/archlinux/arch-install-scripts>
- `pacstrap`:
  <https://gitlab.archlinux.org/archlinux/arch-install-scripts/-/blob/master/pacstrap.in>
- `arch-chroot`:
  <https://gitlab.archlinux.org/archlinux/arch-install-scripts/-/blob/master/arch-chroot.in>
- mkinitcpio manual:
  <https://man.archlinux.org/man/mkinitcpio.8>
- bootctl manual:
  <https://man.archlinux.org/man/bootctl.1>
- Arch serial console:
  <https://wiki.archlinux.org/title/Working_with_the_serial_console>
- Arch cloud images:
  <https://wiki.archlinux.org/title/Arch_Linux_on_a_VPS>

### Alpine Linux

- Alpine downloads:
  <https://alpinelinux.org/downloads/>
- Alpine release branches:
  <https://alpinelinux.org/releases/>
- Alpine installation:
  <https://wiki.alpinelinux.org/wiki/Installation>
- Alpine setup scripts source:
  <https://gitlab.alpinelinux.org/alpine/alpine-conf>

### macOS

- Apple macOS Tahoe 26 software license agreement:
  <https://www.apple.com/legal/sla/docs/macOSTahoe.pdf>
- Apple Virtualization framework:
  <https://developer.apple.com/documentation/virtualization>
- Running macOS in a virtual machine on Apple silicon:
  <https://developer.apple.com/documentation/virtualization/running-macos-in-a-virtual-machine-on-apple-silicon>
- `VZMacOSInstaller`:
  <https://developer.apple.com/documentation/virtualization/vzmacosinstaller>
- Apple silicon boot process:
  <https://support.apple.com/guide/security/boot-process-secac71d5623/web>
- Intel Mac with T2 boot process:
  <https://support.apple.com/guide/security/boot-process-sec5d0fab7c6/web>
- Apple silicon boot modes:
  <https://support.apple.com/guide/security/boot-modes-sec10869885b/web>
- Create a bootable macOS installer:
  <https://support.apple.com/en-us/101578>
- Download and install macOS:
  <https://support.apple.com/en-us/102662>
- QEMU Hypervisor.framework:
  <https://wiki.qemu.org/Features/HVF>

### Windows

- Windows 11 specifications and system requirements:
  <https://www.microsoft.com/en-us/windows/windows-11-specifications>
- Windows Server hardware requirements:
  <https://learn.microsoft.com/en-us/windows-server/get-started/hardware-requirements>
- Windows 11 Enterprise evaluation:
  <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-11-enterprise>
- Windows Server 2025 evaluation:
  <https://www.microsoft.com/en-us/evalcenter/evaluate-windows-server-2025>
- Windows licensing:
  <https://www.microsoft.com/en-us/licensing/product-licensing/windows>
- Windows Setup automation overview:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/windows-setup-automation-overview?view=windows-11>
- Automate Windows Setup:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/automate-windows-setup?view=windows-11>
- How configuration passes work:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/how-configuration-passes-work?view=windows-11>
- Add device drivers during Windows Setup:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/add-device-drivers-to-windows-during-windows-setup?view=windows-11>
- `Microsoft-Windows-PnpCustomizationsWinPE` `DriverPaths`:
  <https://learn.microsoft.com/en-us/windows-hardware/customize/desktop/unattend/microsoft-windows-pnpcustomizationswinpe-driverpaths>
- Windows boot process troubleshooting:
  <https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/windows-boot-issues-troubleshooting>
- BCD settings for UEFI:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/bcd-system-store-settings-for-uefi?view=windows-11>
- BCDBoot command-line options:
  <https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/bcdboot-command-line-options-techref-di?view=windows-11>
- Virtio-win Windows guest drivers:
  <https://github.com/virtio-win/kvm-guest-drivers-windows>
- Virtio-win documentation:
  <https://virtio-win.github.io>
- QEMU Windows Hypervisor Platform:
  <https://www.qemu.org/docs/master/system/whpx.html>

### Kernel, systemd and QEMU

- Kernel initramfs/rootfs:
  <https://docs.kernel.org/filesystems/ramfs-rootfs-initramfs.html>
- systemd root directory discovery:
  <https://systemd.io/ROOTFS_DISCOVERY/>
- Kernel command-line parameters:
  <https://www.kernel.org/doc/html/latest/admin-guide/kernel-parameters.html>
- QEMU system introduction:
  <https://www.qemu.org/docs/master/system/introduction.html>
- QEMU manual:
  <https://www.qemu.org/docs/master/system/qemu-manpage.html>
- QEMU invocation, including TPM emulator options:
  <https://www.qemu.org/docs/master/system/invocation.html>
- QEMU block drivers:
  <https://www.qemu.org/docs/master/system/qemu-block-drivers.html>
- QEMU user networking:
  <https://www.qemu.org/docs/master/system/devices/net.html>
- QEMU x86 target:
  <https://www.qemu.org/docs/master/system/target-i386.html>
- QEMU arm virt machine:
  <https://www.qemu.org/docs/master/system/arm/virt.html>
- QEMU QMP:
  <https://www.qemu.org/docs/master/interop/qmp-spec.html>
