// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ahr::AhrDocument;
use crate::avant::{
    AhrBuild, AhrValidation, AvanTCapabilities, AvanTProvider, EXPECTED_ABI_VERSION,
};
use crate::backend::{
    ExecutionMode, MachineBackend, MachineRuntimeStatus, RunningMachine, StartRequest,
};
use crate::config::{MachineConfig, MemoryBacking};
use crate::error::{AngiusError, Result};
use crate::guest::{GuestManager, GuestOsProfile};
use crate::storage::{DiskInfo, StorageManager};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineState {
    Defined,
    Validated,
    Created,
    Starting,
    Running,
    ShuttingDown,
    Stopped,
    Failed,
    Released,
}

impl MachineState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Defined => "defined",
            Self::Validated => "validated",
            Self::Created => "created",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::ShuttingDown => "shutting_down",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Released => "released",
        }
    }
}

impl std::fmt::Display for MachineState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, Clone)]
pub struct ValidationOutcome {
    pub abi_version: u32,
    pub version_json: String,
    pub capabilities: AvanTCapabilities,
    pub validation: AhrValidation,
    pub build_report: String,
    pub capacity_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MachineStatus {
    pub id: String,
    pub state: MachineState,
    pub backend: &'static str,
    pub execution_mode: Option<ExecutionMode>,
    pub runtime_status: Option<MachineRuntimeStatus>,
    pub pid: Option<u32>,
    pub disk_path: PathBuf,
    pub serial_log: Option<PathBuf>,
    pub capacity_json: Option<String>,
}

/// Owns one virtual computer's lifecycle.
pub struct MachineManager<P: AvanTProvider, B: MachineBackend> {
    config: MachineConfig,
    provider: P,
    backend: B,
    storage: StorageManager,
    guest_manager: GuestManager,
    runtime_dir: PathBuf,
    state: MachineState,
    capabilities: Option<AvanTCapabilities>,
    built: Option<AhrBuild>,
    running: Option<B::Running>,
    disk: Option<DiskInfo>,
}

impl<P: AvanTProvider, B: MachineBackend> MachineManager<P, B> {
    pub fn new(config: MachineConfig, provider: P, backend: B) -> Result<Self> {
        let runtime_dir = default_runtime_dir(&config);
        Self::with_components(
            config,
            provider,
            backend,
            StorageManager::discover(),
            GuestManager::default(),
            runtime_dir,
        )
    }

    pub fn with_components(
        config: MachineConfig,
        provider: P,
        backend: B,
        storage: StorageManager,
        guest_manager: GuestManager,
        runtime_dir: impl Into<PathBuf>,
    ) -> Result<Self> {
        config.validate()?;
        guest_manager.check_machine_compatibility(&config.guest, &config)?;
        let runtime_dir = runtime_dir.into();
        Ok(Self {
            config,
            provider,
            backend,
            storage,
            guest_manager,
            runtime_dir,
            state: MachineState::Defined,
            capabilities: None,
            built: None,
            running: None,
            disk: None,
        })
    }

    pub fn config(&self) -> &MachineConfig {
        &self.config
    }

    pub fn guest(&self) -> &GuestOsProfile {
        &self.config.guest
    }

    pub fn state(&self) -> MachineState {
        self.state
    }

    pub fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    pub fn capabilities(&self) -> Option<&AvanTCapabilities> {
        self.capabilities.as_ref()
    }

    pub fn capacity_json(&self) -> Result<Option<String>> {
        let Some(machine) = self.built.as_ref().and_then(|build| build.machine.as_ref()) else {
            return Ok(None);
        };
        Ok(Some(machine.capacity_json()?))
    }

    pub fn validate(&mut self) -> Result<ValidationOutcome> {
        self.require_state(&[
            MachineState::Defined,
            MachineState::Validated,
            MachineState::Failed,
        ])?;
        self.config.validate()?;
        self.guest_manager.verify_profile(&self.config.guest)?;
        self.guest_manager
            .check_machine_compatibility(&self.config.guest, &self.config)?;

        let abi_version = self.provider.abi_version()?;
        if abi_version != EXPECTED_ABI_VERSION {
            return Err(AngiusError::AvanT(crate::error::AvanTError::AbiMismatch {
                expected: EXPECTED_ABI_VERSION,
                found: abi_version,
            }));
        }
        let version_json = self.provider.version_json()?;
        let capabilities = self.provider.capabilities()?;
        if !capabilities.has_cpu() {
            return Err(AngiusError::Rejected(
                "AvanT reports no CPU execution capability".to_string(),
            ));
        }
        if self.config.gpu.enabled && !capabilities.has_software_gpu() {
            return Err(AngiusError::Rejected(
                "a software GPU was requested, but AvanT reports no software GPU capability"
                    .to_string(),
            ));
        }
        self.check_backing(&capabilities)?;

        let document = AhrDocument::from_machine(&self.config)
            .map_err(|error| AngiusError::Rejected(error.to_string()))?
            .to_json()
            .map_err(|error| AngiusError::Rejected(error.to_string()))?;
        let validation = self.provider.validate_ahr(&document)?;
        if !validation.valid {
            let reason = if validation.errors.is_empty() {
                "AvanT rejected the AHNR specification".to_string()
            } else {
                validation.errors.join("; ")
            };
            return Err(AngiusError::Rejected(reason));
        }

        let build = self.provider.build_ahr(&document)?;
        if !build.accepted {
            return Err(AngiusError::Rejected(build.report_json));
        }
        let capacity_json = build
            .machine
            .as_ref()
            .map(|machine| machine.capacity_json())
            .transpose()?;
        let outcome = ValidationOutcome {
            abi_version,
            version_json,
            capabilities: capabilities.clone(),
            validation,
            build_report: build.report_json.clone(),
            capacity_json: capacity_json.clone(),
        };
        self.capabilities = Some(capabilities);
        self.built = Some(build);
        self.state = MachineState::Validated;
        Ok(outcome)
    }

    pub fn create(&mut self) -> Result<DiskInfo> {
        self.create_with_overwrite(false)
    }

    pub fn create_with_overwrite(&mut self, overwrite: bool) -> Result<DiskInfo> {
        self.require_state(&[MachineState::Validated])?;
        let disk = self
            .storage
            .create_disk(&self.config.storage.disk, overwrite)?;
        self.disk = Some(disk.clone());
        self.state = MachineState::Created;
        Ok(disk)
    }

    pub fn start(&mut self) -> Result<()> {
        self.require_state(&[MachineState::Created])?;
        let disk = self
            .disk
            .as_ref()
            .ok_or_else(|| AngiusError::WrongState("disk has not been created".to_string()))?;
        self.state = MachineState::Starting;
        let request = StartRequest {
            config: self.config.clone(),
            disk_path: disk.path.clone(),
            runtime_dir: self.runtime_dir.clone(),
        };
        match self.backend.start(request) {
            Ok(running) => {
                self.running = Some(running);
                self.state = MachineState::Running;
                Ok(())
            }
            Err(error) => {
                self.state = MachineState::Failed;
                Err(AngiusError::Backend(error))
            }
        }
    }

    pub fn status(&mut self) -> Result<MachineStatus> {
        let runtime_status = match self.running.as_mut() {
            Some(running) => match running.status() {
                Ok(status) => Some(status),
                Err(crate::error::BackendError::Exited(_)) => {
                    self.running = None;
                    self.state = MachineState::Stopped;
                    None
                }
                Err(error) => return Err(AngiusError::Backend(error)),
            },
            None => None,
        };
        if matches!(
            runtime_status,
            Some(MachineRuntimeStatus::Shutdown | MachineRuntimeStatus::InternalError)
        ) {
            if runtime_status == Some(MachineRuntimeStatus::InternalError) {
                self.state = MachineState::Failed;
            } else {
                self.state = MachineState::Stopped;
            }
            self.running = None;
        }
        let (execution_mode, pid, serial_log) = match self.running.as_ref() {
            Some(running) => (
                Some(running.execution_mode()),
                running.pid(),
                Some(self.runtime_dir.join("serial.log")),
            ),
            None => (None, None, None),
        };
        let capacity_json = match self.built.as_ref().and_then(|build| build.machine.as_ref()) {
            Some(machine) => Some(machine.capacity_json()?),
            None => None,
        };
        Ok(MachineStatus {
            id: self.config.id.clone(),
            state: self.state,
            backend: self.backend.name(),
            execution_mode,
            runtime_status,
            pid,
            disk_path: self.config.storage.disk.path.clone(),
            serial_log,
            capacity_json,
        })
    }

    pub fn shutdown(&mut self, timeout: Duration) -> Result<()> {
        self.require_state(&[MachineState::Running])?;
        self.state = MachineState::ShuttingDown;
        let running = self
            .running
            .as_mut()
            .ok_or_else(|| AngiusError::WrongState("no running backend".to_string()))?;
        match running.shutdown(timeout) {
            Ok(()) => {
                self.running = None;
                self.state = MachineState::Stopped;
                Ok(())
            }
            Err(error) => {
                self.state = MachineState::ShuttingDown;
                Err(AngiusError::Backend(error))
            }
        }
    }

    pub fn stop(&mut self) -> Result<()> {
        self.require_state(&[MachineState::Running, MachineState::ShuttingDown])?;
        if let Some(running) = self.running.as_mut() {
            running.stop()?;
        }
        self.running = None;
        self.state = MachineState::Stopped;
        Ok(())
    }

    pub fn release(&mut self) -> Result<()> {
        if matches!(
            self.state,
            MachineState::Running | MachineState::ShuttingDown
        ) {
            self.stop()?;
        }
        self.running = None;
        self.built = None;
        self.disk = None;
        if self.runtime_dir.exists() {
            std::fs::remove_dir_all(&self.runtime_dir)?;
        }
        self.state = MachineState::Released;
        Ok(())
    }

    fn check_backing(&self, capabilities: &AvanTCapabilities) -> Result<()> {
        let guest = self.config.memory.guest_bytes;
        let available = capabilities.memory_available_bytes;
        match self.config.memory.backing {
            MemoryBacking::Allocated if guest > available => Err(AngiusError::Rejected(format!(
                "requested {guest} bytes of preallocated guest RAM, but AvanT reports only {available} bytes available"
            ))),
            MemoryBacking::Overcommit { max_ratio } => {
                if available == 0 {
                    return Err(AngiusError::Rejected(
                        "AvanT reports zero available host memory".to_string(),
                    ));
                }
                let ratio = guest as f64 / available as f64;
                if ratio > max_ratio {
                    return Err(AngiusError::Rejected(format!(
                        "guest RAM overcommit ratio {ratio:.2} exceeds the configured maximum {max_ratio:.2}"
                    )));
                }
                Ok(())
            }
            MemoryBacking::Allocated => Ok(()),
        }
    }

    fn require_state(&self, allowed: &[MachineState]) -> Result<()> {
        if allowed.contains(&self.state) {
            Ok(())
        } else {
            Err(AngiusError::WrongState(format!(
                "state {} is not one of {:?}",
                self.state, allowed
            )))
        }
    }
}

impl<P: AvanTProvider, B: MachineBackend> Drop for MachineManager<P, B> {
    fn drop(&mut self) {
        if let Some(running) = self.running.as_mut() {
            let _ = running.stop();
        }
        let _ = std::fs::remove_dir_all(&self.runtime_dir);
    }
}

fn default_runtime_dir(config: &MachineConfig) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_RUNTIME_ID: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT_RUNTIME_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "angius-{}-{}-{sequence}",
        config.id,
        std::process::id()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avant::MockAvanTProvider;
    use crate::backend::{BackendCapabilities, ExecutionMode, MachineBackend, StartRequest};
    use crate::config::{
        BackendConfig, BackendKind, CpuTopology, DiskFormat, DiskSpec, DisplayConfig,
        ExecutionPreference, FirmwareConfig, GpuConfig, GuestArch, MemoryConfig, NetworkConfig,
        StorageConfig, MACHINE_SCHEMA,
    };
    use crate::error::{AvanTError, BackendError};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct MockRunning {
        stopped: bool,
        mode: ExecutionMode,
    }

    impl RunningMachine for MockRunning {
        fn pid(&self) -> Option<u32> {
            Some(42)
        }
        fn execution_mode(&self) -> ExecutionMode {
            self.mode
        }
        fn status(&mut self) -> std::result::Result<MachineRuntimeStatus, BackendError> {
            Ok(if self.stopped {
                MachineRuntimeStatus::Shutdown
            } else {
                MachineRuntimeStatus::Running
            })
        }
        fn shutdown(&mut self, _timeout: Duration) -> std::result::Result<(), BackendError> {
            self.stopped = true;
            Ok(())
        }
        fn stop(&mut self) -> std::result::Result<(), BackendError> {
            self.stopped = true;
            Ok(())
        }
    }

    struct MockBackend {
        started: Rc<RefCell<Vec<StartRequest>>>,
    }

    impl MachineBackend for MockBackend {
        type Running = MockRunning;
        fn name(&self) -> &'static str {
            "mock"
        }
        fn probe(
            &self,
            _guest_arch: GuestArch,
        ) -> std::result::Result<BackendCapabilities, BackendError> {
            Ok(BackendCapabilities {
                backend: "mock",
                binary: "/bin/true".into(),
                version: "mock".to_string(),
                supported_modes: vec![ExecutionMode::Tcg],
                qmp: true,
                notes: Vec::new(),
            })
        }
        fn start(&self, request: StartRequest) -> std::result::Result<Self::Running, BackendError> {
            self.started.borrow_mut().push(request);
            Ok(MockRunning {
                stopped: false,
                mode: ExecutionMode::Tcg,
            })
        }
    }

    fn config(disk: PathBuf, memory: u64, backing: MemoryBacking) -> MachineConfig {
        MachineConfig {
            schema: MACHINE_SCHEMA.to_string(),
            id: "lifecycle".to_string(),
            name: "lifecycle".to_string(),
            guest_architecture: GuestArch::X86_64,
            guest: GuestOsProfile::generic_linux_iso(
                "test",
                "1",
                GuestArch::X86_64,
                disk.with_extension("iso"),
                "0".repeat(64),
            ),
            cpu: CpuTopology {
                sockets: 1,
                cores_per_socket: 2,
                threads_per_core: 1,
            },
            memory: MemoryConfig {
                guest_bytes: memory,
                backing,
                alignment_bytes: 4096,
            },
            gpu: GpuConfig::none(),
            storage: StorageConfig {
                disk: DiskSpec {
                    path: disk,
                    size_bytes: 128 * 1024 * 1024,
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

    fn setup() -> (
        tempfile::TempDir,
        MachineManager<MockAvanTProvider, MockBackend>,
        Rc<RefCell<Vec<StartRequest>>>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let iso = directory.path().join("test.iso");
        std::fs::write(&iso, b"iso").unwrap();
        let mut config = config(
            directory.path().join("disk.raw"),
            256 * 1024 * 1024,
            MemoryBacking::Allocated,
        );
        if let crate::guest::BootSource::Iso { path, sha256 } = &mut config.guest.boot_source {
            *path = iso;
            *sha256 = None;
        }
        let started = Rc::new(RefCell::new(Vec::new()));
        let backend = MockBackend {
            started: started.clone(),
        };
        let manager = MachineManager::with_components(
            config,
            MockAvanTProvider::default(),
            backend,
            StorageManager::new(None),
            GuestManager::new(true),
            directory.path().join("runtime"),
        )
        .unwrap();
        (directory, manager, started)
    }

    #[test]
    fn lifecycle_validates_creates_starts_and_stops() {
        let (_directory, mut manager, started) = setup();
        assert_eq!(manager.state(), MachineState::Defined);
        manager.validate().unwrap();
        assert_eq!(manager.state(), MachineState::Validated);
        assert!(manager
            .capacity_json()
            .unwrap()
            .unwrap()
            .contains("avant.ahr-capacity/v1"));
        manager.create().unwrap();
        assert_eq!(manager.state(), MachineState::Created);
        manager.start().unwrap();
        assert_eq!(manager.state(), MachineState::Running);
        assert_eq!(started.borrow().len(), 1);
        assert_eq!(manager.status().unwrap().state, MachineState::Running);
        manager.shutdown(Duration::from_secs(1)).unwrap();
        assert_eq!(manager.state(), MachineState::Stopped);
        manager.release().unwrap();
        assert_eq!(manager.state(), MachineState::Released);
    }

    #[test]
    fn validate_rejects_insufficient_allocated_memory() {
        let directory = tempfile::tempdir().unwrap();
        let iso = directory.path().join("test.iso");
        std::fs::write(&iso, b"iso").unwrap();
        let mut config = config(
            directory.path().join("disk.raw"),
            256 * 1024 * 1024,
            MemoryBacking::Allocated,
        );
        if let crate::guest::BootSource::Iso { path, sha256 } = &mut config.guest.boot_source {
            *path = iso;
            *sha256 = None;
        }
        let mut provider = MockAvanTProvider::default();
        provider.capabilities.memory_available_bytes = 64 * 1024 * 1024;
        let mut manager = MachineManager::with_components(
            config,
            provider,
            MockBackend {
                started: Rc::new(RefCell::new(Vec::new())),
            },
            StorageManager::new(None),
            GuestManager::new(true),
            directory.path().join("runtime"),
        )
        .unwrap();
        assert!(matches!(manager.validate(), Err(AngiusError::Rejected(_))));
    }

    #[test]
    fn validate_rejects_an_incompatible_abi() {
        let directory = tempfile::tempdir().unwrap();
        let iso = directory.path().join("test.iso");
        std::fs::write(&iso, b"iso").unwrap();
        let mut config = config(
            directory.path().join("disk.raw"),
            256 * 1024 * 1024,
            MemoryBacking::Allocated,
        );
        if let crate::guest::BootSource::Iso { path, sha256 } = &mut config.guest.boot_source {
            *path = iso;
            *sha256 = None;
        }
        let mut manager = MachineManager::with_components(
            config,
            MockAvanTProvider::default().with_abi_version(2),
            MockBackend {
                started: Rc::new(RefCell::new(Vec::new())),
            },
            StorageManager::new(None),
            GuestManager::new(true),
            directory.path().join("runtime"),
        )
        .unwrap();
        assert!(matches!(
            manager.validate(),
            Err(AngiusError::AvanT(AvanTError::AbiMismatch { .. }))
        ));
    }

    #[test]
    fn start_requires_created_disk() {
        let (_directory, mut manager, _) = setup();
        manager.validate().unwrap();
        assert!(matches!(manager.start(), Err(AngiusError::WrongState(_))));
    }
}
