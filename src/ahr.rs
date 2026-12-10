// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use serde::{Deserialize, Serialize};

use crate::config::{MachineConfig, MemoryBacking};

pub const AHR_SCHEMA: &str = "avant.ahr/v1";

/// The AvanT AHNR document generated from an Angius machine configuration.
///
/// Angius owns the virtual computer and storage/network lifecycle. AvanT
/// validates the artificial CPU, RAM and software-GPU model and reports the
/// distinction between artificial and backed capacity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AhrDocument {
    pub schema: String,
    pub id: String,
    pub kind: String,
    pub backend: String,
    pub workload: String,
    pub scheduling: Scheduling,
    pub overcommit: Overcommit,
    pub cpu: Cpu,
    pub memory: Memory,
    pub gpu: Gpu,
    pub storage: Vec<Storage>,
    pub interconnects: Vec<serde_json::Value>,
    pub queues: Vec<serde_json::Value>,
}

impl AhrDocument {
    pub fn from_machine(config: &MachineConfig) -> Result<Self, crate::error::ConfigError> {
        let vcpus = config.vcpus()?;
        let (overcommit_mode, max_ratio) = match config.memory.backing {
            MemoryBacking::Allocated => ("reject", 1.0),
            MemoryBacking::Overcommit { max_ratio } => ("allow", max_ratio),
        };
        Ok(Self {
            schema: AHR_SCHEMA.to_string(),
            id: format!("ahr:{}", config.id),
            kind: if config.gpu.enabled {
                "heterogeneous".to_string()
            } else {
                "cpu".to_string()
            },
            backend: "auto".to_string(),
            workload: "general".to_string(),
            scheduling: Scheduling {
                policy: "fifo".to_string(),
                isolation: "process-local".to_string(),
            },
            overcommit: Overcommit {
                mode: overcommit_mode.to_string(),
                max_ratio,
            },
            cpu: Cpu {
                units: vec![CpuUnit {
                    id: "cpu:0".to_string(),
                    kind: "matrix".to_string(),
                    vcpus,
                    threads: config.cpu.threads_per_core.max(1),
                    operations: vec!["matmul".to_string()],
                    dtypes: vec!["uint64".to_string()],
                    memory_bytes: 0,
                }],
            },
            memory: Memory {
                spaces: vec![MemorySpace {
                    id: "ram:0".to_string(),
                    domain: "host_ram".to_string(),
                    bytes: config.memory.guest_bytes,
                    alignment: config.memory.alignment_bytes,
                    local: true,
                    provenance: "declared".to_string(),
                }],
            },
            gpu: Gpu {
                enabled: config.gpu.enabled,
                id: "gpu:0".to_string(),
                backend: "software".to_string(),
                vram_bytes: config.gpu.vram_bytes,
                compute_units: config.gpu.compute_units.max(1),
                threads: config.gpu.threads.max(1),
                operations: vec!["matmul".to_string()],
                dtypes: vec!["uint64".to_string()],
            },
            storage: vec![Storage {
                id: "disk:0".to_string(),
                kind: "virtio".to_string(),
                bytes: config.storage.disk.size_bytes,
                backing: "none".to_string(),
                required: false,
            }],
            interconnects: Vec::new(),
            queues: Vec::new(),
        })
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scheduling {
    pub policy: String,
    pub isolation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overcommit {
    pub mode: String,
    pub max_ratio: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    pub units: Vec<CpuUnit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuUnit {
    pub id: String,
    pub kind: String,
    pub vcpus: u32,
    pub threads: u32,
    pub operations: Vec<String>,
    pub dtypes: Vec<String>,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub spaces: Vec<MemorySpace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemorySpace {
    pub id: String,
    pub domain: String,
    pub bytes: u64,
    pub alignment: u64,
    pub local: bool,
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub enabled: bool,
    pub id: String,
    pub backend: String,
    pub vram_bytes: u64,
    pub compute_units: u32,
    pub threads: u32,
    pub operations: Vec<String>,
    pub dtypes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Storage {
    pub id: String,
    pub kind: String,
    pub bytes: u64,
    pub backing: String,
    pub required: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuestArch;
    use crate::config::{
        BackendConfig, BackendKind, CpuTopology, DiskFormat, DiskSpec, DisplayConfig,
        ExecutionPreference, FirmwareConfig, GpuConfig, MemoryConfig, NetworkConfig, StorageConfig,
        MACHINE_SCHEMA,
    };
    use crate::guest::GuestOsProfile;

    fn config(backing: MemoryBacking, gpu: GpuConfig) -> MachineConfig {
        MachineConfig {
            schema: MACHINE_SCHEMA.to_string(),
            id: "test".to_string(),
            name: "test".to_string(),
            guest_architecture: GuestArch::X86_64,
            guest: GuestOsProfile::generic_linux_iso(
                "test",
                "1",
                GuestArch::X86_64,
                "/tmp/test.iso",
                "0".repeat(64),
            ),
            cpu: CpuTopology {
                sockets: 1,
                cores_per_socket: 2,
                threads_per_core: 1,
            },
            memory: MemoryConfig {
                guest_bytes: 128 * 1024 * 1024,
                backing,
                alignment_bytes: 4096,
            },
            gpu,
            storage: StorageConfig {
                disk: DiskSpec {
                    path: "/tmp/test.raw".into(),
                    size_bytes: 128 * 1024 * 1024,
                    format: DiskFormat::Raw,
                },
            },
            network: NetworkConfig::disabled(),
            display: DisplayConfig::Headless,
            firmware: FirmwareConfig::Bios,
            backend: BackendConfig {
                kind: BackendKind::Qemu,
                execution: ExecutionPreference::Auto,
            },
        }
    }

    #[test]
    fn maps_cpu_memory_and_storage() {
        let document =
            AhrDocument::from_machine(&config(MemoryBacking::Allocated, GpuConfig::none()))
                .unwrap();
        assert_eq!(document.schema, AHR_SCHEMA);
        assert_eq!(document.cpu.units[0].vcpus, 2);
        assert_eq!(document.memory.spaces[0].bytes, 128 * 1024 * 1024);
        assert_eq!(document.storage[0].backing, "none");
        assert_eq!(document.overcommit.mode, "reject");
        assert_eq!(document.kind, "cpu");
    }

    #[test]
    fn maps_software_gpu_and_overcommit() {
        let document = AhrDocument::from_machine(&config(
            MemoryBacking::Overcommit { max_ratio: 2.0 },
            GpuConfig::software(256 * 1024 * 1024),
        ))
        .unwrap();
        assert_eq!(document.kind, "heterogeneous");
        assert!(document.gpu.enabled);
        assert_eq!(document.gpu.backend, "software");
        assert_eq!(document.overcommit.mode, "allow");
        assert_eq!(document.overcommit.max_ratio, 2.0);
    }

    #[test]
    fn document_round_trips_as_json() {
        let document =
            AhrDocument::from_machine(&config(MemoryBacking::Allocated, GpuConfig::none()))
                .unwrap();
        let json = document.to_json().unwrap();
        let decoded: AhrDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, document);
    }
}
