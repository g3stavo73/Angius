# Testing

## Unit and integration tests

```bash
cargo test
```

The default suite covers:

- configuration validation and versioned JSON round trips;
- AHNR document generation;
- guest checksum verification and required checksums;
- disk creation, no-overwrite behavior and symlink rejection;
- network plans and loopback restrictions;
- QEMU command construction and execution-mode selection;
- machine lifecycle with a mock provider and mock backend;
- backend error handling;
- native AvanT C ABI loading, validation, build and capacity reporting when
  `AVANT_CAPI_LIB_DIR` or `AVANT_LIBRARY_PATH` is set.

The native integration test prints a skip message when AvanT is not configured.
It does not claim native success in that case.

## Real guest boot test

The boot test is opt-in because it needs QEMU and a verified guest image:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
ANGIUS_TEST_ISO=/tmp/alpine-virt-3.22.2-x86_64.iso \
ANGIUS_TEST_ISO_SHA256=b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5 \
cargo test --test qemu_boot -- --nocapture
```

The test:

1. verifies the ISO SHA-256;
2. loads the native AvanT provider;
3. probes QEMU;
4. validates the machine through AHNR;
5. creates a raw disk;
6. starts QEMU and connects QMP;
7. waits for a real boot marker in the serial log;
8. requests graceful shutdown, then force-stops if the guest does not respond;
9. releases the machine.

Alpine Linux 3.22.2 virt ISO was used for the recorded run. Its published
checksum is in the command above.

## Real Debian installation test

The Debian installer test is opt-in because it downloads packages and takes
roughly 20 minutes under TCG:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
ANGIUS_TEST_DEBIAN_KERNEL=/tmp/debian-netboot/linux \
ANGIUS_TEST_DEBIAN_INITRD=/tmp/debian-netboot/initrd.gz \
ANGIUS_TEST_DEBIAN_PASSWORD_HASH='$6$...' \
cargo test --test debian_install -- --nocapture
```

`ANGIUS_TEST_DEBIAN_PASSWORD_HASH` must be a SHA-512 crypt(3) hash. The test:

1. configures a direct kernel/initrd guest boot;
2. validates the machine through AvanT AHNR;
3. creates an 8 GiB raw virtio disk;
4. starts the Debian installer with a generated preseed served over loopback;
5. requires `ANGIUS_INSTALL_OK` in the serial log;
6. switches the boot source to the installed disk;
7. requires `ANGIUS_BOOT_OK` from the first-boot systemd unit;
8. stops and releases the machine.

Debian 12 (bookworm) x86_64 was installed and booted successfully in the
recorded run on Linux x86_64 with QEMU TCG. The netboot artifacts came from
`deb.debian.org`. KVM was not available. Arch Linux profiles are not exercised
by the default or recorded suite.

## Tooling

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

QEMU installation on Debian/Ubuntu:

```bash
sudo apt-get install qemu-system-x86 qemu-utils
```

KVM is optional. Without `/dev/kvm`, the backend selects TCG and reports it.
