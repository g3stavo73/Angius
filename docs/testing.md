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
- native AvanT C ABI loading, validation, build and capacity reporting; the
  test is compiled but `#[ignore]` because it needs a built `libavant` and an
  explicit `AVANT_CAPI_LIB_DIR` or `AVANT_LIBRARY_PATH`.

The native integration tests are opt-in. `cargo test` compiles them but does
not run them. Run them with `--ignored` and the required environment variables;
an opted-in test fails when its prerequisites are missing instead of reporting
a pass.

## Native and display tests

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
cargo test --test avante_native -- --ignored

cargo test --test vnc_display -- --ignored --nocapture
cargo test --test qemu_pause -- --ignored --nocapture
```

The VNC test binds a loopback display and checks the RFB banner. The pause test
uses real QMP `stop` and `cont` commands and checks the reported status after
each one.

## Real guest boot test

The boot test is opt-in because it needs QEMU and a verified guest image:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
ANGIUS_TEST_ISO=/tmp/alpine-virt-3.22.2-x86_64.iso \
ANGIUS_TEST_ISO_SHA256=b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5 \
cargo test --test qemu_boot -- --ignored --nocapture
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

## Reference performance test

The performance test is a separate opt-in test because it performs real cold
boots. It writes an `angius.performance/v1` report containing the host, QEMU
version, execution mode, machine configuration, observed boot marker and
timings:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/perf" \
ANGIUS_TEST_ISO=/tmp/alpine-virt-3.22.2-x86_64.iso \
ANGIUS_TEST_ISO_SHA256=b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5 \
ANGIUS_PERF_OUT="$PWD/benchmarks/reference/2026-12-11-linux-x86_64/run-1.json" \
cargo test --release --test performance_reference -- --ignored --nocapture
```

Three runs were executed on Linux x86_64 with QEMU TCG. The published baseline,
methodology, raw reports and limitations are in
[performance.md](performance.md). This test does not measure guest CPU or disk
throughput and does not provide a KVM or aarch64 baseline.

## Real Debian installation test

The Debian installer test is opt-in because it downloads packages and takes
roughly 20 minutes under TCG:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
ANGIUS_TEST_DEBIAN_KERNEL=/tmp/debian-netboot/linux \
ANGIUS_TEST_DEBIAN_INITRD=/tmp/debian-netboot/initrd.gz \
ANGIUS_TEST_DEBIAN_PASSWORD_HASH='$6$...' \
cargo test --test debian_install -- --ignored --nocapture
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

No Debian installation was executed in this audit. The path is implemented,
but it requires Debian netboot artifacts, a crypt(3) password hash, QEMU and an
explicit `--ignored` run. Do not claim a successful installation until that
opted-in test has completed with those inputs. Arch Linux profiles are not
exercised by the default suite.

## Android cross-build (not a runtime test)

The library cross-builds for Android arm64, but there is no Android app or
device test. The following only proves that the Rust code compiles for the
target:

```bash
export ANDROID_NDK_HOME=/path/to/android-ndk-r28c
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=\
  "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang"
cargo +1.85.1 build --target aarch64-linux-android
```

It does not prove native loading, QEMU execution, KVM availability, guest boot,
or performance. See [android-feasibility.md](android-feasibility.md).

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
