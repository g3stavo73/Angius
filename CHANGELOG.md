# Changelog

All notable changes to Angius are documented here. The format follows Keep a
Changelog and the project uses semantic versioning.

## [0.2.0] - 2026-12-11

### Added

- Loopback-only VNC display with a virtio GPU and USB input devices.
- QMP pause/resume and a real QMP pause test.
- Opt-in `angius.performance/v1` guest-boot baseline with raw JSON reports,
  named host, QEMU version, execution mode, machine configuration and marker.
- Android host feasibility study covering the arm64 cross-build, QEMU
  packaging/exec constraints, KVM limits and the native AvanT loading gap.

### Changed

- Native, boot, VNC, pause and Debian-install integration tests are ignored by
  default and fail when explicitly selected without their prerequisites.
- Corrected the Debian installer status: the path is implemented but was not
  executed in the audit that produced the 0.2.0 tree.
- Documentation now distinguishes a boot-time baseline from guest CPU, disk and
  application throughput, and keeps KVM/aarch64/Android as explicit non-claims.

### Known gaps

- KVM, Linux aarch64 runtime, macOS/Windows hosts, Windows/macOS guests,
  physical GPU passthrough, guest CPU/disk throughput, snapshots and restore
  remain unavailable or unverified. See `docs/limitations.md`.

## [0.1.0] - 2026-12-10

- First working vertical slice: machine and guest profiles, AvanT C ABI
  provider, QEMU backend, lifecycle, disk creation, networking, VNC, Debian
  installer path and tests.
