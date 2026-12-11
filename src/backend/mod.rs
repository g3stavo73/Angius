// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod qemu;

use std::path::PathBuf;
use std::time::Duration;

use crate::config::{ExecutionPreference, GuestArch, MachineConfig};
use crate::error::BackendError;

pub use qemu::{QemuBackend, QemuRunningMachine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    Tcg,
    Kvm,
}

impl ExecutionMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tcg => "tcg",
            Self::Kvm => "kvm",
        }
    }
}

impl std::fmt::Display for ExecutionMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineRuntimeStatus {
    Running,
    Paused,
    Shutdown,
    InternalError,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendCapabilities {
    pub backend: &'static str,
    pub binary: PathBuf,
    pub version: String,
    pub supported_modes: Vec<ExecutionMode>,
    pub qmp: bool,
    pub notes: Vec<String>,
}

impl BackendCapabilities {
    pub fn supports(&self, mode: ExecutionMode) -> bool {
        self.supported_modes.contains(&mode)
    }

    pub fn select_mode(
        &self,
        preference: ExecutionPreference,
    ) -> Result<ExecutionMode, BackendError> {
        let mode = match preference {
            ExecutionPreference::Auto => {
                if self.supports(ExecutionMode::Kvm) {
                    ExecutionMode::Kvm
                } else {
                    ExecutionMode::Tcg
                }
            }
            ExecutionPreference::Tcg => ExecutionMode::Tcg,
            ExecutionPreference::Kvm => ExecutionMode::Kvm,
        };
        if self.supports(mode) {
            Ok(mode)
        } else {
            Err(BackendError::UnsupportedExecutionMode(
                mode.name().to_string(),
            ))
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartRequest {
    pub config: MachineConfig,
    pub disk_path: PathBuf,
    pub runtime_dir: PathBuf,
    /// When present, boot the guest installer instead of the configured guest
    /// boot source. The installer must write to the same disk.
    pub install: Option<InstallBoot>,
}

#[derive(Debug, Clone)]
pub struct InstallBoot {
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    pub cmdline: String,
}

/// A backend that can execute a complete virtual machine.
pub trait MachineBackend {
    type Running: RunningMachine;

    fn name(&self) -> &'static str;
    fn probe(&self, guest_arch: GuestArch) -> Result<BackendCapabilities, BackendError>;
    fn start(&self, request: StartRequest) -> Result<Self::Running, BackendError>;
}

/// A started machine. Dropping a value must make a best effort to stop the
/// backend process so a failed lifecycle does not leave an orphan.
pub trait RunningMachine {
    fn pid(&self) -> Option<u32>;
    fn execution_mode(&self) -> ExecutionMode;
    fn status(&mut self) -> Result<MachineRuntimeStatus, BackendError>;
    /// Suspends guest execution without releasing its resources.
    fn pause(&mut self) -> Result<(), BackendError>;
    /// Resumes a paused guest.
    fn resume(&mut self) -> Result<(), BackendError>;
    fn shutdown(&mut self, timeout: Duration) -> Result<(), BackendError>;
    fn stop(&mut self) -> Result<(), BackendError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capabilities(modes: Vec<ExecutionMode>) -> BackendCapabilities {
        BackendCapabilities {
            backend: "test",
            binary: "/bin/true".into(),
            version: "test".to_string(),
            supported_modes: modes,
            qmp: true,
            notes: Vec::new(),
        }
    }

    #[test]
    fn auto_prefers_kvm_only_when_supported() {
        assert_eq!(
            capabilities(vec![ExecutionMode::Tcg, ExecutionMode::Kvm])
                .select_mode(ExecutionPreference::Auto)
                .unwrap(),
            ExecutionMode::Kvm
        );
        assert_eq!(
            capabilities(vec![ExecutionMode::Tcg])
                .select_mode(ExecutionPreference::Auto)
                .unwrap(),
            ExecutionMode::Tcg
        );
    }

    #[test]
    fn explicit_kvm_fails_when_unavailable() {
        assert!(matches!(
            capabilities(vec![ExecutionMode::Tcg]).select_mode(ExecutionPreference::Kvm),
            Err(BackendError::UnsupportedExecutionMode(_))
        ));
    }
}
