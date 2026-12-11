# Machine specification

`MachineConfig` is the versioned `angius.machine/v1` document. It is serialized
with `serde` and validated before a disk is created or QEMU is started.

## Example

```json
{
  "schema": "angius.machine/v1",
  "id": "debian-dev",
  "name": "Debian development machine",
  "guest_architecture": "x86_64",
  "guest": {
    "schema": "angius.guest/v1",
    "distribution": "debian",
    "version": "13",
    "architecture": "x86_64",
    "boot_source": {
      "kind": "iso",
      "path": "/var/lib/angius/images/debian-13.2.0-amd64-netinst.iso",
      "sha256": "<published SHA-256>"
    },
    "firmware_requirement": "either",
    "root_disk_required": true,
    "required_devices": ["virtio_block", "serial_console"],
    "compatibility": {
      "minimum_memory_bytes": 536870912,
      "recommended_memory_bytes": 1073741824,
      "notes": "Official installation media."
    }
  },
  "cpu": {
    "sockets": 1,
    "cores_per_socket": 2,
    "threads_per_core": 1
  },
  "memory": {
    "guest_bytes": 536870912,
    "backing": {"mode": "allocated"},
    "alignment_bytes": 4096
  },
  "gpu": {
    "enabled": false,
    "backend": "none",
    "vram_bytes": 0,
    "compute_units": 0,
    "threads": 0
  },
  "storage": {
    "disk": {
      "path": "/var/lib/angius/machines/debian-dev/root.raw",
      "size_bytes": 8589934592,
      "format": "raw"
    }
  },
  "network": {"mode": "disabled"},
  "display": {"mode": "headless"},
  "firmware": {"mode": "bios"},
  "backend": {"kind": "qemu", "execution": "auto"}
}
```

## Fields

| Field | Meaning |
| --- | --- |
| `id` | Stable machine id, ASCII letters/digits/`-`/`_`/`.`, at most 64 bytes |
| `guest_architecture` | `x86_64` or `aarch64`; must match the guest profile |
| `guest` | Distribution-independent guest profile, see [guest-os.md](guest-os.md) |
| `cpu` | Guest-visible topology; `vcpus = sockets * cores_per_socket * threads_per_core` |
| `memory.guest_bytes` | RAM visible to the guest |
| `memory.backing` | `allocated` (QEMU `-mem-prealloc`) or explicit `overcommit` with `max_ratio` |
| `gpu` | `none` or `software`; physical passthrough is rejected |
| `storage.disk` | Dedicated host path, size and `raw`/`qcow2` format |
| `network` | `disabled`, loopback-only `user` forwards, or rejected `tap` |
| `display` | `headless` or loopback-only `vnc`; VNC requires a software GPU |
| `firmware` | BIOS or UEFI code/vars paths |
| `backend` | QEMU and `auto`/`tcg`/`kvm` execution preference |

## Validation rules

- Schema must be exactly `angius.machine/v1`.
- Machine id must be safe for paths and QEMU names.
- At least one vCPU; maximum 256.
- Guest RAM at least 64 MiB and aligned.
- Disk at least 64 MiB; root directory, empty paths and comma-containing paths
  are rejected. Disk creation additionally rejects symlink destinations and
  device/special files.
- Physical GPU and tap networking are explicit unsupported errors.
- VNC must bind to `127.0.0.1`, use a port in 5900-5999 and enable the
  software GPU.
- UEFI paths must be non-empty; the QEMU backend additionally requires the files
  to exist.
- The guest architecture must match the machine architecture.
- aarch64 ISO/disk boot requires UEFI firmware in this milestone.
- `guest.validate_shape()` must pass.

## Resource reporting

`MachineManager::validate` returns an `AhrValidation`, the AHNR build report and
the capacity JSON. `MachineManager::status` also includes `capacity_json` when a
machine has been built. The capacity document keeps `host`, `artificial`,
`backed`, `unavailable` and `execution` separate. Guest-visible vCPUs or RAM are
never reported as physical capacity.
