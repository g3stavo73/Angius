// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::{FirmwareConfig, GuestArch, MachineConfig};
use crate::error::{ConfigError, GuestError};

pub const GUEST_SCHEMA: &str = "angius.guest/v1";

/// A distribution-independent Linux guest profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuestOsProfile {
    pub schema: String,
    pub distribution: String,
    pub version: String,
    pub architecture: GuestArch,
    pub boot_source: BootSource,
    pub firmware_requirement: FirmwareRequirement,
    pub root_disk_required: bool,
    pub required_devices: Vec<RequiredDevice>,
    pub compatibility: GuestCompatibility,
}

impl GuestOsProfile {
    pub fn debian_iso(
        version: impl Into<String>,
        architecture: GuestArch,
        path: impl Into<PathBuf>,
        sha256: impl Into<String>,
    ) -> Self {
        Self::iso(
            "debian",
            version,
            architecture,
            path,
            sha256,
            FirmwareRequirement::Either,
            512 * 1024 * 1024,
        )
    }

    pub fn arch_linux_iso(
        version: impl Into<String>,
        architecture: GuestArch,
        path: impl Into<PathBuf>,
        sha256: impl Into<String>,
    ) -> Self {
        Self::iso(
            "arch",
            version,
            architecture,
            path,
            sha256,
            FirmwareRequirement::UefiOnly,
            768 * 1024 * 1024,
        )
    }

    pub fn generic_linux_iso(
        distribution: impl Into<String>,
        version: impl Into<String>,
        architecture: GuestArch,
        path: impl Into<PathBuf>,
        sha256: impl Into<String>,
    ) -> Self {
        Self::iso(
            distribution,
            version,
            architecture,
            path,
            sha256,
            FirmwareRequirement::Either,
            256 * 1024 * 1024,
        )
    }

    fn iso(
        distribution: impl Into<String>,
        version: impl Into<String>,
        architecture: GuestArch,
        path: impl Into<PathBuf>,
        sha256: impl Into<String>,
        firmware_requirement: FirmwareRequirement,
        minimum_memory_bytes: u64,
    ) -> Self {
        Self {
            schema: GUEST_SCHEMA.to_string(),
            distribution: distribution.into(),
            version: version.into(),
            architecture,
            boot_source: BootSource::Iso {
                path: path.into(),
                sha256: Some(sha256.into()),
            },
            firmware_requirement,
            root_disk_required: true,
            required_devices: vec![RequiredDevice::VirtioBlock, RequiredDevice::SerialConsole],
            compatibility: GuestCompatibility {
                minimum_memory_bytes,
                recommended_memory_bytes: minimum_memory_bytes.saturating_mul(2),
                notes: "Uses official installation media; the guest installer owns partitioning."
                    .to_string(),
            },
        }
    }

    pub fn validate_shape(&self) -> Result<(), ConfigError> {
        if self.schema != GUEST_SCHEMA {
            return Err(ConfigError::InvalidField {
                field: "guest.schema",
                reason: format!("expected {GUEST_SCHEMA}"),
            });
        }
        if self.distribution.trim().is_empty() || self.version.trim().is_empty() {
            return Err(ConfigError::InvalidField {
                field: "guest",
                reason: "distribution and version must not be empty".to_string(),
            });
        }
        if self.compatibility.minimum_memory_bytes == 0 {
            return Err(ConfigError::InvalidField {
                field: "guest.compatibility.minimum_memory_bytes",
                reason: "must be greater than zero".to_string(),
            });
        }
        self.boot_source.validate_shape()?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirmwareRequirement {
    BiosOnly,
    UefiOnly,
    Either,
}

impl FirmwareRequirement {
    pub fn accepts(self, firmware: &FirmwareConfig) -> bool {
        matches!(
            (self, firmware),
            (Self::Either, _)
                | (Self::BiosOnly, FirmwareConfig::Bios)
                | (Self::UefiOnly, FirmwareConfig::Uefi { .. })
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BootSource {
    Iso {
        path: PathBuf,
        sha256: Option<String>,
    },
    Disk {
        path: PathBuf,
        sha256: Option<String>,
    },
    Kernel {
        kernel: Artifact,
        initrd: Option<Artifact>,
        cmdline: String,
    },
}

impl BootSource {
    pub fn validate_shape(&self) -> Result<(), ConfigError> {
        let path = match self {
            Self::Iso { path, .. } | Self::Disk { path, .. } => path,
            Self::Kernel { kernel, .. } => &kernel.path,
        };
        if path.as_os_str().is_empty() {
            return Err(ConfigError::InvalidPath {
                path: path.clone(),
                reason: "boot source path must not be empty".to_string(),
            });
        }
        if path.to_string_lossy().contains(',') {
            return Err(ConfigError::InvalidPath {
                path: path.clone(),
                reason: "boot source path must not contain ','".to_string(),
            });
        }
        Ok(())
    }

    pub fn primary_path(&self) -> &Path {
        match self {
            Self::Iso { path, .. } | Self::Disk { path, .. } => path,
            Self::Kernel { kernel, .. } => &kernel.path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub path: PathBuf,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuestCompatibility {
    pub minimum_memory_bytes: u64,
    pub recommended_memory_bytes: u64,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredDevice {
    VirtioBlock,
    VirtioNet,
    VirtioGpu,
    SerialConsole,
    UefiFirmware,
}

/// Verifies guest artifacts and checks a profile against a machine configuration.
#[derive(Debug, Clone)]
pub struct GuestManager {
    allow_unverified_sources: bool,
}

impl Default for GuestManager {
    fn default() -> Self {
        Self::new(false)
    }
}

impl GuestManager {
    pub fn new(allow_unverified_sources: bool) -> Self {
        Self {
            allow_unverified_sources,
        }
    }

    pub fn verify_profile(&self, profile: &GuestOsProfile) -> Result<(), GuestError> {
        profile
            .validate_shape()
            .map_err(|error| GuestError::InvalidProfile(error.to_string()))?;
        self.verify_boot_source(profile)
    }

    pub fn verify_boot_source(&self, profile: &GuestOsProfile) -> Result<(), GuestError> {
        match &profile.boot_source {
            BootSource::Iso { path, sha256 } => self.verify_artifact(path, sha256.as_deref(), true),
            BootSource::Disk { path, sha256 } => {
                self.verify_artifact(path, sha256.as_deref(), false)
            }
            BootSource::Kernel {
                kernel,
                initrd,
                cmdline: _,
            } => {
                self.verify_artifact(&kernel.path, kernel.sha256.as_deref(), true)?;
                if let Some(initrd) = initrd {
                    self.verify_artifact(&initrd.path, initrd.sha256.as_deref(), true)?;
                }
                Ok(())
            }
        }
    }

    pub fn check_machine_compatibility(
        &self,
        profile: &GuestOsProfile,
        machine: &MachineConfig,
    ) -> Result<(), GuestError> {
        if profile.architecture != machine.guest_architecture {
            return Err(GuestError::InvalidProfile(format!(
                "guest architecture {} does not match machine architecture {}",
                profile.architecture, machine.guest_architecture
            )));
        }
        if machine.memory.guest_bytes < profile.compatibility.minimum_memory_bytes {
            return Err(GuestError::InvalidProfile(format!(
                "{} {} requires at least {} bytes of guest RAM",
                profile.distribution, profile.version, profile.compatibility.minimum_memory_bytes
            )));
        }
        if !profile.firmware_requirement.accepts(&machine.firmware) {
            return Err(GuestError::MissingRequirement(
                "the guest firmware requirement".to_string(),
            ));
        }
        for device in &profile.required_devices {
            match device {
                RequiredDevice::UefiFirmware
                    if !matches!(machine.firmware, FirmwareConfig::Uefi { .. }) =>
                {
                    return Err(GuestError::MissingRequirement("UEFI firmware".to_string()));
                }
                RequiredDevice::VirtioNet
                    if matches!(machine.network, crate::config::NetworkConfig::Disabled) =>
                {
                    return Err(GuestError::MissingRequirement(
                        "virtio networking".to_string(),
                    ));
                }
                RequiredDevice::VirtioGpu => {
                    return Err(GuestError::MissingRequirement(
                        "a guest virtio-gpu display device; display/session support is not implemented"
                            .to_string(),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn verify_artifact(
        &self,
        path: &Path,
        checksum: Option<&str>,
        checksum_required: bool,
    ) -> Result<(), GuestError> {
        let metadata =
            std::fs::metadata(path).map_err(|_| GuestError::MissingArtifact(path.into()))?;
        if !metadata.is_file() {
            return Err(GuestError::NotAFile(path.into()));
        }
        let Some(expected) = checksum else {
            if checksum_required && !self.allow_unverified_sources {
                return Err(GuestError::ChecksumRequired(path.into()));
            }
            return Ok(());
        };
        let expected = normalize_checksum(expected)?;
        let actual = sha256_file(path)?;
        if actual != expected {
            return Err(GuestError::ChecksumMismatch {
                path: path.into(),
                expected,
                actual,
            });
        }
        Ok(())
    }
}

fn normalize_checksum(value: &str) -> Result<String, GuestError> {
    let value = value.trim();
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(GuestError::InvalidChecksum(value.to_string()));
    }
    Ok(value.to_ascii_lowercase())
}

fn sha256_file(path: &Path) -> Result<String, GuestError> {
    let file = File::open(path).map_err(|_| GuestError::MissingArtifact(path.into()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|_| GuestError::MissingArtifact(path.into()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn profile_with_source(path: PathBuf, checksum: Option<&str>) -> GuestOsProfile {
        let mut profile =
            GuestOsProfile::generic_linux_iso("test", "1", GuestArch::X86_64, path, "00");
        if let BootSource::Iso { sha256, .. } = &mut profile.boot_source {
            *sha256 = checksum.map(str::to_string);
        }
        profile
    }

    #[test]
    fn checksum_is_verified() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.iso");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"hello angius").unwrap();
        let checksum = "4f4c9b0c3d8a8c0f8f0c1c1c4b9a2f9d4c3b2a1f0e9d8c7b6a5f4e3d2c1b0a99";
        // Use a checksum computed by sha256_file so the test checks the real path.
        let actual = sha256_file(&path).unwrap();
        let profile = profile_with_source(path, Some(&actual));
        GuestManager::default().verify_profile(&profile).unwrap();
        let profile =
            profile_with_source(profile.boot_source.primary_path().into(), Some(checksum));
        assert!(matches!(
            GuestManager::default().verify_profile(&profile),
            Err(GuestError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn checksum_is_required_by_default() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.iso");
        std::fs::write(&path, b"hello").unwrap();
        let profile = profile_with_source(path, None);
        assert!(matches!(
            GuestManager::default().verify_profile(&profile),
            Err(GuestError::ChecksumRequired(_))
        ));
        GuestManager::new(true).verify_profile(&profile).unwrap();
    }

    #[test]
    fn invalid_checksum_shape_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.iso");
        std::fs::write(&path, b"hello").unwrap();
        let profile = profile_with_source(path, Some("abc"));
        assert!(matches!(
            GuestManager::default().verify_profile(&profile),
            Err(GuestError::InvalidChecksum(_))
        ));
    }
}
