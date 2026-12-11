# Execution backends and QEMU

## Backend trait

```rust
pub trait MachineBackend {
    type Running: RunningMachine;
    fn name(&self) -> &'static str;
    fn probe(&self, guest_arch: GuestArch) -> Result<BackendCapabilities, BackendError>;
    fn start(&self, request: StartRequest) -> Result<Self::Running, BackendError>;
}
```

`QemuBackend` is the only production implementation. The trait keeps the
machine manager independent of QEMU-specific details and leaves room for another
full-system backend later.

## QEMU selection

`QemuBackend::discover` looks for `qemu-system-x86_64` or
`qemu-system-aarch64` on `PATH`. A caller can pass an explicit binary to
`QemuBackend::new`.

`probe` reports:

- QEMU version;
- supported execution modes;
- whether QMP is available;
- whether KVM is usable;
- notes about software emulation and the private management socket.

TCG is always the software-emulation fallback. KVM is added only when:

1. QEMU lists KVM in `-accel help`;
2. `/dev/kvm` exists;
3. the guest architecture matches the host architecture.

`execution = "auto"` prefers KVM when it is available and otherwise selects TCG.
An explicit `kvm` request fails if KVM is not available; it does not silently
fall back. `MachineStatus.execution_mode` reports the mode actually used.

## Command shape

The QEMU command is built without a shell and uses:

```text
-no-user-config -nodefaults -no-reboot
-display none -monitor none
-serial file:<runtime>/serial.log
-qmp unix:<runtime>/qmp.sock,server=on,wait=off
-machine q35|virt,accel=tcg|kvm
-cpu max|host
-smp cpus=...,sockets=...,cores=...,threads=...
-m <MiB> [-mem-prealloc]
-drive file=<disk>,if=virtio,format=raw|qcow2
-cdrom <iso> -boot order=d,menu=off
-nic none
```

UEFI uses pflash code/vars drives. User networking adds a virtio-net-pci device
and loopback-only `hostfwd` entries. The QMP socket is a Unix socket inside a
`0700` runtime directory and is never exposed over TCP.

## QMP

`QmpClient` performs the QMP greeting, sends `qmp_capabilities`, and supports:

- `query-status` for machine status;
- `stop` and `cont` for pause/resume;
- `system_powerdown` for graceful shutdown;
- `quit` for forced stop.

QMP events are ignored while waiting for a command response. Read/write
timeouts produce typed `BackendError` values.

## Display and sessions

The serial console is written to `runtime/serial.log` and remains the
non-graphical session integration point. `DisplayConfig::Vnc` adds a
loopback-only QEMU VNC server, a virtio-vga or virtio-gpu-pci adapter and USB
keyboard/tablet input. It is not a remote display product: the bind address must
be `127.0.0.1` and the port must be in the 5900-5999 display range.

## Unsupported backends

There is no libvirt, VirtualBox, VMware, cloud or remote execution backend in
this milestone. Adding one should implement `MachineBackend`; it should not
change `MachineManager`.
