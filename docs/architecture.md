# Architecture

**Status:** implemented foundation for Linux x86_64 with QEMU. Linux aarch64
uses the same code path but was not runtime-verified in this environment.

## 1. Boundary with AvanT

Angius owns the complete virtual computer. AvanT owns the artificial hardware
model.

| Responsibility | Owner |
| --- | --- |
| Machine profiles, guest profiles, lifecycle | Angius |
| Virtual disk and network configuration | Angius |
| QEMU process and QMP control | Angius |
| Guest boot, shutdown and status | Angius |
| Artificial CPU topology, RAM model, software GPU/VRAM | AvanT |
| Physical host discovery and capacity accounting | AvanT |
| AHNR validation and build reports | AvanT |

Angius does not reimplement AvanT's CPU, memory, device or resource engine.
`AhrDocument::from_machine` translates a `MachineConfig` into an
`avant.ahr/v1` document. The native provider sends that document through the
versioned C ABI. The build report and capacity JSON remain available to Angius
and its callers.

## 2. Rust modules

```text
src/
  lib.rs
  error.rs          typed public errors
  config.rs         angius.machine/v1, validation, display/firmware/backend
  ahr.rs            AvanT AHNR document generation
  guest.rs          angius.guest/v1 profiles, boot sources, checksum verification
  avant/
    mod.rs          AvanTProvider trait, typed reports, MockAvanTProvider
    native.rs       libloading + versioned C ABI provider
  backend/
    mod.rs          MachineBackend and RunningMachine traits, capability selection
    qemu.rs         QEMU discovery, command construction, QMP, process control
  storage.rs        raw/qcow2 disk creation and path validation
  network.rs        safe network plans: isolated or user networking
  manager.rs        MachineManager lifecycle and status
```

`MachineManager` is generic over `AvanTProvider` and `MachineBackend`. Tests use
`MockAvanTProvider` and a mock backend. Production uses
`NativeAvanTProvider` and `QemuBackend`.

## 3. Lifecycle

```text
Defined
  | validate()
  v
Validated
  | create()
  v
Created
  | start()
  v
Starting -> Running
             | shutdown()        | stop()
             v                   v
          Stopped             Stopped
             | release()
             v
          Released
```

- `validate` checks the configuration, guest artifact checksum, host backing,
  AvanT ABI version, AvanT capabilities, AHNR validation and AHNR build.
- `create` creates the virtual disk. It refuses to overwrite unless the caller
  explicitly asks.
- `start` asks the backend to probe QEMU and start the machine. A start failure
  moves to `Failed`; the disk is retained and the runtime directory is cleaned
  on release/drop.
- `status` queries QMP. If QEMU exits, the state becomes `Stopped`.
- `shutdown` sends `system_powerdown` through QMP and waits.
- `stop` sends `quit`, then kills the process if it does not exit.
- `release` stops any running process, releases the AHNR build handle and
  removes the private runtime directory. It does not delete the disk.

Dropping `MachineManager` or a running backend makes a best effort to stop the
process so a failed lifecycle does not leave an orphan.

## 4. Resource honesty

The configuration keeps the four resource concepts separate:

1. **Physical host resources** — reported by AvanT capabilities.
2. **Virtual/guest-visible resources** — `cpu`, `memory.guest_bytes`,
   `gpu.vram_bytes` and the guest profile.
3. **Backing resources** — `memory.backing`, QEMU `-mem-prealloc`, AvanT
   `backed` capacity, and the actual disk.
4. **Execution performance** — `MachineStatus.execution_mode` and AvanT's
   `execution` section. Angius never derives performance from guest-visible
   vCPUs.

`MachineManager::validate` rejects preallocated memory above AvanT's available
memory and rejects an overcommit ratio above the configured maximum. The AHNR
capacity report remains the authoritative structured record.

## 5. Guest and backend split

`GuestManager` verifies distribution-independent guest profiles and their
artifacts. `QemuBackend` turns a validated machine into a QEMU command and QMP
session. The guest profile never names a fixed distribution inside the machine
manager; Debian, Arch and other Linux profiles are data.

The QEMU backend uses:

- `qemu-system-<arch>` for full-system emulation;
- `-machine <q35|virt>,accel=<tcg|kvm>`;
- `-smp` and `-m` for guest topology and RAM;
- a virtio block disk;
- ISO, disk or kernel/initrd boot;
- optional UEFI pflash;
- QMP on a private Unix socket, including pause/resume;
- headless display with a serial log, or a loopback-only VNC display with a
  virtio GPU when configured.

## 6. Management and security

QMP is never exposed over TCP. The runtime directory is created with mode
`0700`, and the QMP socket is a Unix socket inside it. Disk creation rejects
symlink destinations and refuses to replace user data unless explicitly told to.
Networking is disabled by default; user networking accepts only loopback host
forwards. Tap networking is rejected because it requires host privileges and is
not implemented.

See [backends.md](backends.md), [avant-integration.md](avant-integration.md) and
[limitations.md](limitations.md).
