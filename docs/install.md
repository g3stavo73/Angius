# Automated Debian installation

Angius can run the official Debian installer unattended and then boot the
installed disk. Installation is a guest lifecycle owned by Angius; AvanT still
owns the artificial hardware and capacity accounting.

This is not a Linux distribution. Angius uses Debian's own netboot kernel,
initrd and archive. It does not build or modify a kernel or a distribution.

## Contract

`angius.install/v1` is a JSON-serializable `DebianInstallPlan`:

```json
{
  "schema": "angius.install/v1",
  "version": "12",
  "architecture": "x86_64",
  "kernel": "/images/debian-12-amd64/linux",
  "initrd": "/images/debian-12-amd64/initrd.gz",
  "preseed": {
    "hostname": "angius",
    "domain": "local",
    "timezone": "Etc/UTC",
    "locale": "en_US.UTF-8",
    "keyboard": "us",
    "root_password_crypted": "$6$...",
    "username": "angius",
    "user_password_crypted": "$6$...",
    "disk": "/dev/vda",
    "mirror_host": "deb.debian.org",
    "mirror_directory": "/debian",
    "suite": "bookworm",
    "packages": ["openssh-server"],
    "install_marker": "ANGIUS_INSTALL_OK",
    "boot_marker": "ANGIUS_BOOT_OK"
  }
}
```

Passwords are crypt(3) hashes. Plaintext is rejected. Hostnames, usernames,
package names, device paths and markers are validated before a preseed document
is rendered, so a caller cannot inject extra preseed directives or shell
commands.

## Lifecycle

```rust
use std::time::Duration;
use angius::install::{DebianInstallPlan, DebianPreseed};

let preseed = DebianPreseed::new(
    "angius",
    "$6$...",
    "angius",
    "$6$...",
    "/dev/vda",
);
let plan = DebianInstallPlan::new(
    "12",
    GuestArch::X86_64,
    "/images/debian-12-amd64/linux",
    "/images/debian-12-amd64/initrd.gz",
    preseed,
);

machine.validate()?;
machine.create()?;
let outcome = machine.install_debian(&plan, Duration::from_secs(60 * 60))?;
assert!(outcome.install_marker_observed);

machine.verify_installed_boot(Duration::from_secs(10 * 60))?;
```

`start_install` starts the installer and returns; `wait_for_install` waits for
QEMU to exit. `install_debian` combines both. A successful wait requires the
installer to write `ANGIUS_INSTALL_OK` to the serial log. A missing marker is a
failed installation, not a successful one.

After installation Angius changes the guest boot source to the installed disk
and enters `installed_unverified`. `verify_installed_boot` boots that disk and
requires `ANGIUS_BOOT_OK` from a first-boot systemd unit installed by the
preseed late command. Only then does the machine enter `installed_verified`.

## Preseed delivery

The preseed document is served by a loopback-only HTTP listener on an ephemeral
port. QEMU user networking exposes the host loopback as `10.0.2.2` to the guest,
so the installer fetches:

```text
http://10.0.2.2:<ephemeral-port>/preseed.cfg
```

Installation therefore requires `network.backend = "user"`. An isolated or tap
network is rejected before QEMU starts.

The listener only answers `/preseed.cfg`. It does not expose the host
filesystem, QMP or any other path.

## What is verified

Unit tests verify preseed rendering, injection rejection, JSON round-tripping,
kernel command-line construction, HTTP delivery and the manager state machine
with a mock backend.

A real Debian 12 (bookworm) installation was completed on Linux x86_64 with QEMU
TCG, the official Debian netboot kernel and initrd, and `deb.debian.org` as the
archive. The run installed onto an 8 GiB virtio disk, wrote the install marker,
rebooted from the installed disk, wrote the first-boot marker and reached
`installed_verified`. The opt-in test is
`tests/debian_install.rs`; see [testing.md](testing.md).

The installation did not use KVM or a graphical desktop task. The test disables
installer task selection and installs only `openssh-server` in addition to the
base system. Different Debian versions, mirrors, architectures or package sets
are not claimed as verified.
