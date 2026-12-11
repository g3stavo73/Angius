# Android host feasibility

**Status:** Phase 3 feasibility study, 2026-12-11. Android is **not supported**
by Angius. No Android app, Android guest, or Android device was used. This
document records the evidence, the blockers, and the smallest next step.

The target model is fixed:

```text
Android = host operating system
Angius  = virtual computer platform
Debian/Arch Linux = guest operating system
```

Android remains untouched: no root, no system-partition or kernel changes, no
unauthorized host access. Any future work must use app-owned storage and respect
Android's sandbox, linker, and background-execution rules.

## 1. Environment actually used

| Item | Value |
| --- | --- |
| Host | Debian GNU/Linux 13 (trixie), x86_64 |
| Kernel | Linux 6.8.0 |
| `/dev/kvm` | absent |
| Host QEMU | `qemu-system-x86_64` 10.0.13, `qemu-img` |
| `qemu-system-aarch64` | not installed |
| Android SDK / emulator / `adb` | not installed |
| Android device / ARM64 Linux host | not available |
| Android NDK | r28c, used from `/tmp` |
| Rust Android target | `aarch64-linux-android`, std installed with rustup |

The host can cross-compile but cannot run Android. A build is not a runtime
validation.

## 2. Findings

### 2.1 Can QEMU build and run for ARM64 Android in a no-root app sandbox?

**Build:** external Android-targeted QEMU builds exist. Termux packages
`qemu-system-aarch64` for Android arm64, including a headless subpackage, and
uses the Android NDK toolchain and Android-specific linker flags. Limbo and
`vm-forge` are examples of QEMU-based Android applications; `vm-forge` documents
packaging QEMU as `libqemu_system_aarch64.so` in `jniLibs/arm64-v8a` and
launching it from `ApplicationInfo.nativeLibraryDir`. These are prior-art
claims from their projects, not tests run here.

**Run:** no Android-targeted QEMU was built or executed in this study. Angius
has no Android backend and no APK. The classification is **PLANNED / external
prior art**, not implemented or validated by Angius.

The no-root execution path is constrained:

- Android 10+ untrusted apps targeting API 29 cannot `execve()` files in the
  writable app home directory. The documented reason is W^X: executable code
  must come from the APK or another read-only, signed source.
- A native executable can be packaged in the APK native library directory as a
  `lib*.so` and launched from there, or loaded through `/system/bin/linker64`.
  This is what Termux, Limbo-derived projects, and `vm-forge` rely on.
- QEMU TCG needs executable memory for translated code. Stock AOSP allows
  `execmem` for `untrusted_app` (the `appdomain` policy includes
  `allow appdomain self:process execmem`), but hardened distributions can deny
  it. QEMU must be tested on the target ROM; this is not guaranteed by AOSP.
- QEMU system mode is a long-running native process. It needs a foreground
  service and a user-visible notification; Android can still reclaim the
  process under memory pressure.

### 2.2 Is KVM exposed to a non-root app?

**No, not as a supported third-party app capability.**

- `/dev/kvm` was absent on the test host. That says nothing about a phone, but
  there was no phone to inspect.
- Android's supported virtualization API is the Android Virtualization
  Framework (AVF), built on pKVM. The `android.system.virtualmachine` APIs are
  `@SystemApi` and require the restricted
  `android.permission.MANAGE_VIRTUAL_MACHINE` permission. In Android 14 the
  permission was available only to privileged apps; in Android 15 it is
  available to preinstalled apps. It can be granted to a development app with
  `adb shell pm grant`, which is not a normal-user deployment path.
- Some devices expose `/dev/kvm` with broad permissions, and `adb shell` or a
  rooted device can use it. That is device-specific and outside the no-root,
  no-system-change constraint.
- The realistic baseline for an ordinary installed app is **QEMU TCG software
  emulation**, not KVM.

### 2.3 Can the native AvanT library load on Android?

**Cross-build: yes. Runtime load: unverified.**

AvanT was cross-built for `arm64-v8a`, API 29, with NDK r28c:

```bash
export ANDROID_NDK_HOME=/path/to/android-ndk-r28c
cmake --preset android-arm64
cmake --build --preset android-arm64
```

`build/android-arm64/libavant.so` is an AArch64 shared object with:

```text
SONAME: libavant.so
NEEDED: libm.so, libc++_shared.so, libdl.so, libc.so
LOAD segments aligned to 0x4000 (16 KB)
```

A C ABI probe was cross-built as an AArch64 PIE with interpreter
`/system/bin/linker64` and `NEEDED: libavant.so`. Neither artifact was executed.

Packaging requirements for an Android app:

- put `libavant.so` and `libc++_shared.so` in `lib/arm64-v8a/`;
- keep native libraries uncompressed and 16 KB-aligned for Android 15+ devices;
- load from the app native library namespace; do not depend on
  `LD_LIBRARY_PATH` or private platform libraries;
- pass an explicit path to `NativeAvanTProvider::load` or use a JNI loader that
  knows `ApplicationInfo.nativeLibraryDir`. The current `load(None)` search
  list is Unix/desktop-oriented and does not include the Android native library
  directory.

The C ABI itself is suitable: opaque handles, version negotiation, no C++
exceptions across the boundary, and no process-global assumptions beyond the
documented process-local handle lifetime.

### 2.4 Can Angius itself build for Android?

**Cross-build: yes, library only. Runtime: unverified.**

The Rust library cross-builds:

```bash
cargo +1.85.1 build --target aarch64-linux-android
```

with the NDK linker:

```bash
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=\
  $ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang
```

The build produced `libangius.rlib`. Angius is currently a library, not a
JNI/CDylib application, so this does not produce an installable Android app.

The current QEMU backend is desktop-oriented:

- `QemuBackend::discover` searches `PATH` for `qemu-system-*`; Android apps do
  not have a useful `PATH` or a system QEMU.
- `QemuBackend::start` uses `std::process::Command` and expects to spawn QEMU
  and connect to a Unix-socket QMP endpoint.
- `StorageManager` invokes `qemu-img` as a separate process.
- `QemuBackend` runs QEMU with `-display none` or loopback VNC; a host app still
  needs a VNC client or an embedded display surface.

Unix-domain sockets themselves are available on Android, and loopback TCP for
VNC is available. The blocker is process execution and QEMU packaging, not QMP
transport by itself.

## 3. Evidence classification

| Area | Classification | Evidence |
| --- | --- | --- |
| AvanT arm64 Android cross-build | **EXECUTED** | NDK r28c build; ELF inspection |
| AvanT Android library load | **NOT EXECUTED** | no Android device/emulator/linker |
| Angius Android library cross-build | **EXECUTED** | `cargo build --target aarch64-linux-android` |
| Angius Android app / JNI | **NOT IMPLEMENTED** | no Android application target |
| Android QEMU execution | **PLANNED / external prior art** | Termux/Limbo/vm-forge projects; not built here |
| KVM on non-root Android | **NOT AVAILABLE as supported app API** | AVF is `@SystemApi`; no `/dev/kvm` on host |
| Android guest boot | **NOT EXECUTED** | no Android host or device |
| Android performance | **NOT MEASURED** | no runtime |

## 4. What would be required

### 4.1 Minimal native-loading fixture

1. Add an Android host app (Kotlin/Java + JNI) that packages `libavant.so` and
   `libc++_shared.so`.
2. Load the library from `ApplicationInfo.nativeLibraryDir`.
3. Call `avant_capi_abi_version()` and `avant_engine_capabilities_json()`.
4. Log the ABI version, capability JSON, device model, Android release, page
   size, and SELinux mode.
5. Run it on a real arm64 device and record `adb logcat` output.

This is the smallest test that turns "cross-build verified" into "loaded and
executed on Android". It does not boot a guest.

### 4.2 QEMU backend

Choose one of these, explicitly:

- **Embedded QEMU:** build QEMU as a shared library, run it in the app process,
  and replace QMP with an in-process control interface. This avoids `execve`
  but increases the native integration surface and crash blast radius.
- **Packaged native executable:** package QEMU as a `libqemu_system_aarch64.so`
  executable in the APK native library directory, launch it through
  `/system/bin/linker64` or the native library path, and keep QMP over a private
  Unix socket. This matches existing Android QEMU projects but depends on
  Android's native-library execution behaviour.

The packaged-executable path is closer to the existing Angius backend; the
embedded path avoids process-execution restrictions. Neither is implemented.

### 4.3 Android-specific lifecycle

- Foreground service with a persistent notification and the correct service
  type; do not assume indefinite background execution.
- App-private storage for disks and guest images; scoped storage rules apply.
- Battery-optimization and process-death handling; the VM must be restartable
  or recoverable after the host kills the app.
- A display path that does not require a desktop X11/Wayland server: loopback
  VNC with an in-app client, or an embedded renderer.
- A storage path that does not require spawning `qemu-img`; use raw images or a
  library-based qcow2 implementation.

### 4.4 Validation gate

Do not call Android supported until all of the following are recorded:

1. A real arm64 Android device (model, Android release, page size, SELinux mode).
2. APK install and native library load.
3. AvanT ABI/capability call from the app.
4. QEMU launch from the app sandbox.
5. A real Debian or Arch Linux arm64 guest boot.
6. Evidence of guest execution, not just a QEMU process start.
7. A clear statement of KVM/TCG mode and measured performance, if any.

Until then, the honest classification is: **cross-build feasibility only;
Android support not implemented and not validated.**

## 5. References

- Android 10 behaviour changes, "Removed execute permission for app home
  directory":
  <https://developer.android.com/about/versions/10/behavior-changes-10>
- Android linker namespaces:
  <https://source.android.com/docs/core/architecture/partitions/linker-namespace>
- Android native library namespaces:
  <https://source.android.com/docs/core/permissions/namespaces_libraries>
- AVF overview: <https://source.android.com/docs/core/virtualization>
- AVF API README, including `@SystemApi` and `MANAGE_VIRTUAL_MACHINE`:
  <https://android.googlesource.com/platform/packages/modules/Virtualization/+/refs/heads/main/libs/framework-virtualization/README.md>
- 16 KB page sizes:
  <https://developer.android.com/guide/practices/page-sizes>
- Foreground service timeouts:
  <https://developer.android.com/develop/background-work/services/fgs/timeout>
- Termux QEMU package build:
  <https://github.com/termux/termux-packages/blob/master/packages/qemu-system-x86-64-headless/build.sh>
- `vm-forge` Android QEMU packaging:
  <https://github.com/dev-boffin-io/vm-forge>
