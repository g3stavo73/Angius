# Security and limitations

## Implemented and verified

- Linux x86_64 build and tests.
- Native AvanT C ABI v1 loading, capabilities, AHNR validation/build and
  capacity reporting.
- QEMU TCG detection and real Alpine Linux 3.22 ISO boot smoke test.
- Raw disk creation; qcow2 creation when `qemu-img` is installed.
- QMP status, pause/resume, graceful powerdown request and forced stop.
- Loopback-only VNC display with a virtio GPU and USB input devices, verified
  by an RFB banner exchange in the QEMU integration test.
- Private QMP Unix socket; no TCP management listener.
- Isolated networking by default; loopback-only user port forwards.
- Guest checksum verification with SHA-256.

## Not implemented

- KVM execution was not tested because `/dev/kvm` is unavailable in this
  environment. The detection path is implemented; do not claim KVM is verified.
- Linux aarch64 is in the architecture and build strategy but was not
  runtime-verified here. aarch64 ISO/disk boot requires UEFI firmware; aarch64
  BIOS ISO boot is rejected.
- Android is not a supported host. The Rust library and the AvanT C ABI library
  cross-build for arm64 Android, but no APK, Android QEMU backend, native load,
  guest boot, or performance measurement has been executed. KVM is not a
  supported non-root app capability; AVF is a system API. See
  [android-feasibility.md](android-feasibility.md).
- macOS and Windows hosts are not supported by the current Unix-socket QMP
  implementation.
- Physical GPU passthrough, CUDA/HIP/Vulkan/SYCL, device memory, storage
  backing in AvanT, remote memory and asynchronous queues are unavailable.
- Tap networking, SPICE display, sessions, snapshots and restore are not
  implemented. VNC is loopback-only; there is no authentication layer beyond
  the local bind and no remote display transport.
- Guest image download, signature verification beyond SHA-256, and image update
  management are not implemented.
- The unattended Debian installer path is implemented but was not verified in
  this audit. It requires Debian 12 (bookworm) x86_64 netboot artifacts, a
  crypt(3) password hash, QEMU, and an explicit opt-in run. Do not describe a
  rendered preseed or a command path as a completed installation.
- Windows guests are not implemented. Windows Server 2025 is the intended first
  Windows target; Windows 11 additionally requires vTPM, Secure Boot-capable
  OVMF, and a supported CPU model.
- macOS guests are unsupported on Linux hosts. Apple's license permits macOS
  virtualization only on Apple-branded hardware, and Apple's supported macOS VM
  path is the Virtualization framework, not QEMU. See
  [the operating system ecosystem study](operating-system-ecosystem-study.md).
- No frontend or CLI is provided. Angius is a library.
- No security isolation claim is made beyond the QEMU process and the private
  QMP socket. Guest/host separation depends on QEMU and the host kernel.

## Security rules

- QMP is Unix-socket only and the runtime directory is `0700`.
- The QEMU command is built as an argument vector, never through a shell.
- Disk paths reject symlinks and never overwrite silently.
- Guest artifacts require a checksum unless a caller explicitly opts out.
- Host forwards must bind to `127.0.0.1`; IPv6 forwarding is not implemented.
- Angius does not require root and does not disable host security mechanisms.
- Unsupported requests return explicit errors; they are not mapped to unrelated
  hardware.

## Performance

TCG is software emulation and is significantly slower than KVM. Angius reports
the selected mode and has a published Alpine Linux cold-boot baseline on one
Linux x86_64 TCG host. It does not benchmark guest CPU, disk or application
throughput, and no KVM, aarch64 or second-host baseline exists. Do not infer
performance from guest-visible vCPUs, RAM or VRAM. See
[performance.md](performance.md).

## Platform claims

Only Linux x86_64 is runtime-verified in this repository. Linux aarch64 code
paths are present but unverified. Do not describe cross-builds, dry runs or
command generation as a successful guest boot.
