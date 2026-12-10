// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::path::Path;

use angius::config::{
    BackendConfig, BackendKind, CpuTopology, DiskFormat, DiskSpec, DisplayConfig,
    ExecutionPreference, FirmwareConfig, GpuConfig, GuestArch, MachineConfig, MemoryBacking,
    MemoryConfig, NetworkConfig, StorageConfig, MACHINE_SCHEMA,
};
use angius::guest::{BootSource, GuestOsProfile};

pub fn machine_config(
    directory: &Path,
    iso: &Path,
    checksum: Option<String>,
    memory_bytes: u64,
) -> MachineConfig {
    let mut guest = GuestOsProfile::generic_linux_iso(
        "test-linux",
        "test",
        GuestArch::X86_64,
        iso,
        checksum.clone().unwrap_or_else(|| "0".repeat(64)),
    );
    if let BootSource::Iso { sha256, .. } = &mut guest.boot_source {
        *sha256 = checksum;
    }
    MachineConfig {
        schema: MACHINE_SCHEMA.to_string(),
        id: "integration-test".to_string(),
        name: "integration test".to_string(),
        guest_architecture: GuestArch::X86_64,
        guest,
        cpu: CpuTopology {
            sockets: 1,
            cores_per_socket: 2,
            threads_per_core: 1,
        },
        memory: MemoryConfig {
            guest_bytes: memory_bytes,
            backing: MemoryBacking::Allocated,
            alignment_bytes: 4096,
        },
        gpu: GpuConfig::none(),
        storage: StorageConfig {
            disk: DiskSpec {
                path: directory.join("guest.raw"),
                size_bytes: 512 * 1024 * 1024,
                format: DiskFormat::Raw,
            },
        },
        network: NetworkConfig::disabled(),
        display: DisplayConfig::Headless,
        firmware: FirmwareConfig::Bios,
        backend: BackendConfig {
            kind: BackendKind::Qemu,
            execution: ExecutionPreference::Tcg,
        },
    }
}
