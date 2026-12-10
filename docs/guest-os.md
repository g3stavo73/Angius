# Guest operating systems

Angius uses a distribution-independent `angius.guest/v1` profile. The machine
manager never hardcodes Debian or Arch Linux.

The profile currently models Linux installation media. Windows and macOS are
separate ecosystems with different licensing, firmware, and automation; they
are not represented by a Linux guest profile. See
[the operating system ecosystem study](operating-system-ecosystem-study.md).
macOS guests are unsupported on Linux hosts. Windows Server 2025 is the intended
first Windows target.

## Profile fields

- `distribution` and `version`;
- `architecture`;
- `boot_source`;
- `firmware_requirement`;
- `root_disk_required`;
- `required_devices`;
- `compatibility` (minimum/recommended RAM and notes).

## Boot sources

| Kind | Use |
| --- | --- |
| `iso` | Official installer or live media; requires a published SHA-256 |
| `disk` | Existing bootable disk; checksum is optional because the disk is mutable |
| `kernel` | Direct kernel/initrd boot with an append command line |

`GuestManager` verifies every artifact before `MachineManager::validate`
succeeds. ISO and kernel artifacts require a SHA-256 unless the caller
explicitly constructs `GuestManager::new(true)`; that bypass is intended for
local experiments, not for distribution.

## Debian and Arch Linux

Both are first-class data profiles:

```rust
use angius::config::GuestArch;
use angius::guest::GuestOsProfile;

let debian = GuestOsProfile::debian_iso(
    "13", GuestArch::X86_64, "/images/debian-13.2.0-amd64-netinst.iso", sha256,
);
let arch = GuestOsProfile::arch_linux_iso(
    "2026.12.01", GuestArch::X86_64, "/images/archlinux-x86_64.iso", sha256,
);
```

Arch Linux requires UEFI in the built-in profile. Set
`firmware.mode = "uefi"` and provide OVMF code/vars paths. Debian accepts BIOS or
UEFI.

## Unattended Debian installation

Debian can be installed from the official netboot kernel and initrd with a
generated preseed document. `MachineManager::install_debian` runs the installer,
requires an install marker in the serial log, switches the boot source to the
installed disk and optionally verifies a first-boot marker. See
[install.md](install.md).

This path uses Debian's own installer and archive. Angius does not build a Linux
distribution or a kernel.

## Image policy

Angius does not bundle a guest image and does not download one automatically.
The caller supplies official installation media and its published checksum.
This keeps licensing, distribution and update policy with the caller. A future
image manager can download and verify media behind the same profile boundary.

Angius does not create a custom Linux distribution and does not modify the
Linux kernel.

## Root disk

`root_disk_required` is a compatibility hint. The actual virtual disk is
`MachineConfig.storage.disk`. For installer media, the guest installer owns
partitioning inside that disk. For direct disk boot, the boot source disk may be
the same path as the storage disk or a separate read-only image.
