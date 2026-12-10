// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::ConfigError;
use crate::guest::GuestOsProfile;

pub const MACHINE_SCHEMA: &str = "angius.machine/v1";
pub const MIN_MEMORY_BYTES: u64 = 64 * 1024 * 1024;
pub const MIN_DISK_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_VCPUS: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuestArch {
    X86_64,
    Aarch64,
}

impl GuestArch {
    pub fn qemu_system_binary(self) -> &'static str {
        match self {
            Self::X86_64 => "qemu-system-x86_64",
            Self::Aarch64 => "qemu-system-aarch64",
        }
    }

    pub fn qemu_machine(self) -> &'static str {
        match self {
            Self::X86_64 => "q35",
            Self::Aarch64 => "virt",
        }
    }
}

impl std::fmt::Display for GuestArch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::X86_64 => formatter.write_str("x86_64"),
            Self::Aarch64 => formatter.write_str("aarch64"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineConfig {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub guest_architecture: GuestArch,
    pub guest: GuestOsProfile,
    pub cpu: CpuTopology,
    pub memory: MemoryConfig,
    pub gpu: GpuConfig,
    pub storage: StorageConfig,
    pub network: NetworkConfig,
    #[serde(default)]
    pub display: DisplayConfig,
    pub firmware: FirmwareConfig,
    pub backend: BackendConfig,
}

impl MachineConfig {
    pub fn from_json(document: &str) -> Result<Self, ConfigError> {
        let config: Self =
            serde_json::from_str(document).map_err(|error| ConfigError::InvalidField {
                field: "document",
                reason: error.to_string(),
            })?;
        config.validate()?;
        Ok(config)
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn vcpus(&self) -> Result<u32, ConfigError> {
        let sockets = self.cpu.sockets;
        let cores = self.cpu.cores_per_socket;
        let threads = self.cpu.threads_per_core;
        let vcpus = sockets
            .checked_mul(cores)
            .and_then(|value| value.checked_mul(threads))
            .ok_or_else(|| ConfigError::InvalidField {
                field: "cpu",
                reason: "topology multiplication overflowed".to_string(),
            })?;
        if vcpus == 0 || vcpus > MAX_VCPUS {
            return Err(ConfigError::InvalidField {
                field: "cpu",
                reason: format!("vcpu count must be between 1 and {MAX_VCPUS}"),
            });
        }
        Ok(vcpus)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema != MACHINE_SCHEMA {
            return Err(ConfigError::UnsupportedSchema(self.schema.clone()));
        }
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(ConfigError::InvalidMachineId(self.id.clone()));
        }
        if self.name.trim().is_empty() {
            return Err(ConfigError::InvalidField {
                field: "name",
                reason: "must not be empty".to_string(),
            });
        }
        self.vcpus()?;

        if self.memory.guest_bytes < MIN_MEMORY_BYTES {
            return Err(ConfigError::InvalidField {
                field: "memory.guest_bytes",
                reason: format!("must be at least {MIN_MEMORY_BYTES} bytes"),
            });
        }
        if self.memory.alignment_bytes < 4096
            || !self.memory.alignment_bytes.is_power_of_two()
            || self.memory.alignment_bytes > 2 * 1024 * 1024
        {
            return Err(ConfigError::InvalidField {
                field: "memory.alignment_bytes",
                reason: "must be a power of two between 4096 and 2097152".to_string(),
            });
        }
        if self.memory.guest_bytes % self.memory.alignment_bytes != 0 {
            return Err(ConfigError::InvalidField {
                field: "memory.guest_bytes",
                reason: "must be aligned to memory.alignment_bytes".to_string(),
            });
        }
        match self.memory.backing {
            MemoryBacking::Allocated => {}
            MemoryBacking::Overcommit { max_ratio } => {
                if !max_ratio.is_finite() || !(1.0..=64.0).contains(&max_ratio) {
                    return Err(ConfigError::InvalidField {
                        field: "memory.backing.max_ratio",
                        reason: "must be finite and between 1.0 and 64.0".to_string(),
                    });
                }
            }
        }

        if self.gpu.enabled {
            if self.gpu.backend == GpuBackend::Physical {
                return Err(ConfigError::Unsupported(
                    "physical GPU passthrough is not implemented".to_string(),
                ));
            }
            if self.gpu.backend == GpuBackend::None {
                return Err(ConfigError::InvalidField {
                    field: "gpu.backend",
                    reason: "an enabled GPU must select the software backend".to_string(),
                });
            }
            if self.gpu.vram_bytes == 0 || self.gpu.compute_units == 0 || self.gpu.threads == 0 {
                return Err(ConfigError::InvalidField {
                    field: "gpu",
                    reason: "vram_bytes, compute_units and threads must be greater than zero"
                        .to_string(),
                });
            }
        } else if self.gpu.backend != GpuBackend::None || self.gpu.vram_bytes != 0 {
            return Err(ConfigError::InvalidField {
                field: "gpu",
                reason: "a disabled GPU must use backend 'none' and zero VRAM".to_string(),
            });
        }

        if self.storage.disk.path.as_os_str().is_empty() {
            return Err(ConfigError::InvalidPath {
                path: self.storage.disk.path.clone(),
                reason: "must not be empty".to_string(),
            });
        }
        if self.storage.disk.path == std::path::Path::new("/") {
            return Err(ConfigError::InvalidPath {
                path: self.storage.disk.path.clone(),
                reason: "must not be the host root directory".to_string(),
            });
        }
        if self.storage.disk.path.to_string_lossy().contains(',') {
            return Err(ConfigError::InvalidPath {
                path: self.storage.disk.path.clone(),
                reason: "must not contain ',' because QEMU option values are comma-separated"
                    .to_string(),
            });
        }
        if self.storage.disk.size_bytes < MIN_DISK_BYTES {
            return Err(ConfigError::InvalidField {
                field: "storage.disk.size_bytes",
                reason: format!("must be at least {MIN_DISK_BYTES} bytes"),
            });
        }

        crate::network::NetworkManager::validate(&self.network)?;

        match &self.display {
            DisplayConfig::Headless => {}
            DisplayConfig::Vnc { bind, port } => {
                if bind != "127.0.0.1" {
                    return Err(ConfigError::Unsupported(
                        "VNC must bind to 127.0.0.1; remote display exposure is not implemented"
                            .to_string(),
                    ));
                }
                if !(5900..=5999).contains(port) {
                    return Err(ConfigError::InvalidField {
                        field: "display.port",
                        reason: "VNC port must be between 5900 and 5999".to_string(),
                    });
                }
                if !self.gpu.enabled {
                    return Err(ConfigError::InvalidField {
                        field: "display",
                        reason: "VNC requires gpu.enabled=true so the guest has a display adapter"
                            .to_string(),
                    });
                }
            }
        }

        match &self.firmware {
            FirmwareConfig::Bios => {}
            FirmwareConfig::Uefi { code, vars } => {
                if code.as_os_str().is_empty() || vars.as_os_str().is_empty() {
                    return Err(ConfigError::InvalidField {
                        field: "firmware",
                        reason: "UEFI code and vars paths must not be empty".to_string(),
                    });
                }
                if code.to_string_lossy().contains(',') || vars.to_string_lossy().contains(',') {
                    return Err(ConfigError::InvalidPath {
                        path: code.clone(),
                        reason: "UEFI paths must not contain ','".to_string(),
                    });
                }
            }
        }

        if self.guest_architecture != self.guest.architecture {
            return Err(ConfigError::ArchitectureMismatch {
                guest: self.guest_architecture.to_string(),
                profile: self.guest.architecture.to_string(),
            });
        }
        if self.guest_architecture == GuestArch::Aarch64
            && matches!(self.firmware, FirmwareConfig::Bios)
            && !matches!(
                self.guest.boot_source,
                crate::guest::BootSource::Kernel { .. }
            )
        {
            return Err(ConfigError::Unsupported(
                "aarch64 ISO/disk boot requires UEFI firmware in this milestone".to_string(),
            ));
        }
        self.guest.validate_shape()?;

        if self.backend.kind != BackendKind::Qemu {
            return Err(ConfigError::Unsupported(
                "only the QEMU backend is implemented".to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CpuTopology {
    pub sockets: u32,
    pub cores_per_socket: u32,
    pub threads_per_core: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryConfig {
    /// RAM visible to the guest.
    pub guest_bytes: u64,
    /// How the host backs that RAM.
    pub backing: MemoryBacking,
    pub alignment_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum MemoryBacking {
    /// Request preallocated host memory from the backend.
    Allocated,
    /// Explicitly permit a configured-to-host memory ratio above 1.0.
    Overcommit { max_ratio: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuConfig {
    pub enabled: bool,
    pub backend: GpuBackend,
    pub vram_bytes: u64,
    pub compute_units: u32,
    pub threads: u32,
}

impl GpuConfig {
    pub fn none() -> Self {
        Self {
            enabled: false,
            backend: GpuBackend::None,
            vram_bytes: 0,
            compute_units: 0,
            threads: 0,
        }
    }

    pub fn software(vram_bytes: u64) -> Self {
        Self {
            enabled: true,
            backend: GpuBackend::Software,
            vram_bytes,
            compute_units: 1,
            threads: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    None,
    Software,
    Physical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageConfig {
    pub disk: DiskSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskSpec {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub format: DiskFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskFormat {
    Raw,
    Qcow2,
}

impl DiskFormat {
    pub fn qemu_name(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Qcow2 => "qcow2",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum NetworkConfig {
    Disabled,
    User { host_forwards: Vec<PortForward> },
    Tap { interface: String },
}

impl NetworkConfig {
    pub fn disabled() -> Self {
        Self::Disabled
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortForward {
    pub host_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub protocol: PortProtocol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortProtocol {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum FirmwareConfig {
    Bios,
    Uefi { code: PathBuf, vars: PathBuf },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DisplayConfig {
    #[default]
    Headless,
    Vnc {
        bind: String,
        port: u16,
    },
}

impl DisplayConfig {
    /// QEMU names VNC displays by number; TCP port 5900+n maps to display n.
    pub fn vnc_display_number(&self) -> Option<u16> {
        match self {
            Self::Vnc { port, .. } => port.checked_sub(5900),
            Self::Headless => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendConfig {
    pub kind: BackendKind,
    pub execution: ExecutionPreference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Qemu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionPreference {
    Auto,
    Tcg,
    Kvm,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::GuestOsProfile;

    fn config() -> MachineConfig {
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
                guest_bytes: 256 * 1024 * 1024,
                backing: MemoryBacking::Allocated,
                alignment_bytes: 4096,
            },
            gpu: GpuConfig::none(),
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
    fn valid_configuration_passes() {
        config().validate().unwrap();
        assert_eq!(config().vcpus().unwrap(), 2);
    }

    #[test]
    fn configuration_round_trips_and_rejects_unknown_fields() {
        let original = config();
        let json = original.to_json_pretty().unwrap();
        let decoded = MachineConfig::from_json(&json).unwrap();
        assert_eq!(decoded, original);
        let with_unknown = json.replacen("\"schema\"", "\"unexpected\": true, \"schema\"", 1);
        assert!(MachineConfig::from_json(&with_unknown).is_err());
    }

    #[test]
    fn physical_gpu_is_rejected() {
        let mut config = config();
        config.gpu = GpuConfig {
            enabled: true,
            backend: GpuBackend::Physical,
            vram_bytes: 1024,
            compute_units: 1,
            threads: 1,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Unsupported(_))
        ));
    }

    #[test]
    fn loopback_vnc_with_software_gpu_is_valid() {
        let mut config = config();
        config.gpu = GpuConfig::software(256 * 1024 * 1024);
        config.display = DisplayConfig::Vnc {
            bind: "127.0.0.1".to_string(),
            port: 5905,
        };
        config.validate().unwrap();
        assert_eq!(config.display.vnc_display_number(), Some(5));
    }

    #[test]
    fn public_vnc_binding_is_rejected() {
        let mut config = config();
        config.gpu = GpuConfig::software(256 * 1024 * 1024);
        config.display = DisplayConfig::Vnc {
            bind: "0.0.0.0".to_string(),
            port: 5900,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Unsupported(_))
        ));
    }

    #[test]
    fn vnc_without_gpu_is_rejected() {
        let mut config = config();
        config.display = DisplayConfig::Vnc {
            bind: "127.0.0.1".to_string(),
            port: 5900,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::InvalidField {
                field: "display",
                ..
            })
        ));
    }

    #[test]
    fn vnc_port_outside_display_range_is_rejected() {
        let mut config = config();
        config.gpu = GpuConfig::software(256 * 1024 * 1024);
        config.display = DisplayConfig::Vnc {
            bind: "127.0.0.1".to_string(),
            port: 6000,
        };
        assert!(matches!(
            config.validate(),
            Err(ConfigError::InvalidField {
                field: "display.port",
                ..
            })
        ));
    }

    #[test]
    fn overcommit_ratio_is_bounded() {
        let mut config = config();
        config.memory.backing = MemoryBacking::Overcommit { max_ratio: 0.5 };
        assert!(config.validate().is_err());
    }

    #[test]
    fn zero_alignment_is_rejected_without_panicking() {
        let mut config = config();
        config.memory.alignment_bytes = 0;
        assert!(config.validate().is_err());
    }

    #[test]
    fn comma_in_a_disk_path_is_rejected() {
        let mut config = config();
        config.storage.disk.path = "/tmp/not,valid.raw".into();
        assert!(config.validate().is_err());
    }
}
