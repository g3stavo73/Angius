# Angius

Angius is a virtual computer environment powered by **AvanT AHNR** — Artificial
Hardware, Not Real.

AvanT owns the artificial hardware model: artificial CPUs, guest-visible RAM,
software-GPU/VRAM accounting, capacity provenance and resource limits. Angius
owns the virtual computer: machine profiles, guest OS profiles, virtual disks,
networking, the execution backend, boot, status and shutdown.

Angius is not a Linux distribution, a Linux kernel, a replacement for Debian or
Arch Linux, or a competing artificial-hardware engine. It is the platform that
runs a Linux guest on top of AvanT-managed artificial resources and QEMU.

## Status

**0.2.0 foundation and performance evidence.** This repository contains a working first vertical slice:

- versioned `angius.machine/v1` configuration;
- configurable `angius.guest/v1` Linux guest profiles;
- an `AvanTProvider` boundary with a native C ABI provider and a mock provider;
- QEMU detection, QMP control, TCG/KVM probing, explicit execution-mode
  reporting, and pause/resume;
- headless operation by default, or a loopback-only VNC display with a virtio
  GPU and USB input devices;
- raw and qcow2 virtual disk creation with no silent overwrite;
- isolated-by-default networking and loopback-only port forwards;
- validated machine lifecycle: define, validate, create, start, status, graceful
  shutdown, pause, resume, forced stop and release;
- an unattended Debian installer path (`angius.install/v1`) with a generated
  preseed, loopback-only HTTP delivery, install-marker enforcement and a
  first-boot marker check before a machine is called verified;
- tests for lifecycle, resource validation, checksum verification, QEMU command
  construction, installer planning, preseed injection rejection and backend
  errors;
- a real guest boot smoke test using an official Alpine Linux ISO when
  `ANGIUS_TEST_ISO` and its SHA-256 are supplied;
- a reproducible guest-boot reference baseline (`angius.performance/v1`) with
  raw reports, named host, QEMU version and run count.

The QEMU backend has been exercised on Linux x86_64 with QEMU TCG and a real
Alpine Linux 3.22 guest boot. The unattended Debian installer path is implemented
but was not executed in this audit; it requires Debian netboot artifacts, a
crypt(3) password hash and an explicit opt-in test run. KVM was not available on
that host. Arch Linux remains an implemented guest profile that has not been
booted in that environment. See
[docs/limitations.md](docs/limitations.md).

## Relationship to AvanT

```text
Angius
  MachineConfig + GuestOsProfile
        |
        v
  AhrDocument (avant.ahr/v1)
        |
        v
  AvanT C ABI (libavant)  ->  artificial CPU, RAM, software GPU, capacity
        |
        v
  QEMU + QMP              ->  real virtual machine, guest boot, devices,
                            loopback VNC display
```

The integration is a native library boundary. Angius does not use Python
subprocesses, the discontinued AvanT CLI or shell-command parsing. The provider
trait keeps the rest of Angius independent of FFI details.

## Requirements

- Linux x86_64 or Linux aarch64 host.
- Stable Rust and Cargo (edition 2021, Rust 1.85 or newer).
- Android is not a supported host. The arm64 Android cross-build and the
  QEMU/KVM/AvanT blockers are recorded in
  [docs/android-feasibility.md](docs/android-feasibility.md); no Android app or
  guest boot is implemented.
- QEMU system emulation for the guest architecture:
  - `qemu-system-x86_64` for x86_64 guests;
  - `qemu-system-aarch64` for aarch64 guests.
- `qemu-img` for qcow2 disks. Raw disks work without it.
- AvanT 0.5.0 or a compatible C ABI version 1 library.

KVM is optional. If `/dev/kvm` is available and the guest architecture matches
the host, `execution = "auto"` prefers KVM. Otherwise Angius uses QEMU TCG
software emulation and says so in its reports. KVM is never assumed.

## Build and test

Build AvanT first:

```bash
cmake -S ../AvanT-framework -B ../AvanT-framework/build/dev -G Ninja \
  -DCMAKE_BUILD_TYPE=Debug -DAVANT_BUILD_CAPI=ON
cmake --build ../AvanT-framework/build/dev
```

Then build and test Angius:

```bash
cargo build
cargo test
```

The native AvanT integration test is opt-in and ignored by default:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" cargo test --test avante_native -- --ignored
```

The real QEMU boot test is opt-in and requires an official Linux ISO plus its
published SHA-256 checksum:

```bash
AVANT_CAPI_LIB_DIR="$PWD/../AvanT-framework/build/dev" \
ANGIUS_TEST_ISO=/path/to/alpine-virt-3.22.2-x86_64.iso \
ANGIUS_TEST_ISO_SHA256=b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5 \
cargo test --test qemu_boot -- --ignored --nocapture
```

`cargo test` does not run ignored integration tests. An explicitly enabled
test fails when its prerequisites are missing; it does not report a pass
without exercising the real backend. See [docs/testing.md](docs/testing.md).

## Library use

Angius is a library, not a CLI. A host application defines a machine, validates
it against AvanT, creates its disk, starts QEMU and controls it through QMP:

```rust
use angius::backend::QemuBackend;
use angius::guest::GuestManager;
use angius::manager::MachineManager;
use angius::storage::StorageManager;
use angius::NativeAvanTProvider;

let provider = NativeAvanTProvider::load(None)?;
let backend = QemuBackend::discover();
let mut machine = MachineManager::with_components(
    config,
    provider,
    backend,
    StorageManager::discover(),
    GuestManager::default(),
    runtime_dir,
)?;

machine.validate()?;   // AvanT AHNR validation and build
machine.create()?;     // create the virtual disk
machine.start()?;      // start QEMU and connect QMP
let status = machine.status()?;
machine.shutdown(std::time::Duration::from_secs(30))?;
```

The machine configuration and guest profile are documented in
[docs/machine-spec.md](docs/machine-spec.md) and [docs/guest-os.md](docs/guest-os.md).

## Documentation

- [Architecture](docs/architecture.md)
- [Machine specification](docs/machine-spec.md)
- [Guest operating systems](docs/guest-os.md)
- [Automated Debian installation](docs/install.md)
- [Operating system ecosystem research and integration study](docs/operating-system-ecosystem-study.md)
- [Execution backends and QEMU](docs/backends.md)
- [AvanT C ABI integration](docs/avant-integration.md)
- [Android host feasibility](docs/android-feasibility.md)
- [Performance evidence](docs/performance.md)
- [Security and limitations](docs/limitations.md)
- [Testing](docs/testing.md)
- [Changelog](CHANGELOG.md)

## Non-goals

Angius does not implement a CPU instruction emulator, a Linux kernel, a Linux
distribution, a desktop environment or an IaaS control plane. It does not
silently map unsupported hardware to unrelated devices, expose QMP over a
public network interface, or claim a guest booted when only a command was
generated.

## License

Apache-2.0. See [LICENSE](LICENSE).
