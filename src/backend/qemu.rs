// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{
    BackendCapabilities, ExecutionMode, InstallBoot, MachineBackend, MachineRuntimeStatus,
    RunningMachine, StartRequest,
};
use crate::config::{DisplayConfig, FirmwareConfig, GuestArch, MachineConfig, MemoryBacking};
use crate::error::BackendError;

const QMP_TIMEOUT: Duration = Duration::from_secs(5);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct QemuBackend {
    binary: Option<PathBuf>,
}

impl Default for QemuBackend {
    fn default() -> Self {
        Self::discover()
    }
}

impl QemuBackend {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: Some(binary.into()),
        }
    }

    pub fn discover() -> Self {
        Self { binary: None }
    }

    pub fn binary(&self) -> Option<&Path> {
        self.binary.as_deref()
    }

    pub fn command_for(
        &self,
        request: &StartRequest,
        capabilities: &BackendCapabilities,
    ) -> Result<CommandSpec, BackendError> {
        request
            .config
            .validate()
            .map_err(|error| BackendError::InvalidConfiguration(error.to_string()))?;
        let mode = capabilities.select_mode(request.config.backend.execution)?;
        let binary = capabilities.binary.clone();
        let qmp_socket = request.runtime_dir.join("qmp.sock");
        let serial_log = request.runtime_dir.join("serial.log");
        let stderr_log = request.runtime_dir.join("qemu.stderr.log");
        let mut args = Vec::<OsString>::new();

        push_pair(&mut args, "-name", format!("angius-{}", request.config.id));
        push(&mut args, "-no-user-config");
        push(&mut args, "-nodefaults");
        push(&mut args, "-no-reboot");
        add_display(&mut args, &request.config)?;
        add_gpu(&mut args, &request.config);
        push_pair(&mut args, "-monitor", "none");
        push_pair(
            &mut args,
            "-serial",
            format!("file:{}", serial_log.display()),
        );
        push_pair(
            &mut args,
            "-qmp",
            format!("unix:{},server=on,wait=off", qmp_socket.display()),
        );
        push_pair(&mut args, "-rtc", "base=utc");

        let machine = format!(
            "{},accel={}",
            request.config.guest_architecture.qemu_machine(),
            mode.name()
        );
        push_pair(&mut args, "-machine", machine);
        match mode {
            ExecutionMode::Tcg => push_pair(&mut args, "-cpu", "max"),
            ExecutionMode::Kvm => push_pair(&mut args, "-cpu", "host"),
        }

        let vcpus = request
            .config
            .vcpus()
            .map_err(|error| BackendError::InvalidConfiguration(error.to_string()))?;
        push_pair(
            &mut args,
            "-smp",
            format!(
                "cpus={},sockets={},cores={},threads={}",
                vcpus,
                request.config.cpu.sockets,
                request.config.cpu.cores_per_socket,
                request.config.cpu.threads_per_core
            ),
        );
        let memory_mib = request.config.memory.guest_bytes / (1024 * 1024);
        push_pair(&mut args, "-m", format!("{memory_mib}M"));
        if request.config.memory.backing == MemoryBacking::Allocated {
            push(&mut args, "-mem-prealloc");
        }

        add_disk(&mut args, &request.disk_path, &request.config);
        match &request.install {
            Some(install) => add_install_boot(&mut args, install),
            None => add_boot_source(&mut args, &request.config)?,
        }
        add_firmware(&mut args, &request.config)?;
        add_network(&mut args, &request.config)?;

        Ok(CommandSpec {
            program: binary,
            args,
            qmp_socket,
            serial_log,
            stderr_log,
            execution_mode: mode,
        })
    }

    fn resolve_binary(&self, guest_arch: GuestArch) -> Result<PathBuf, BackendError> {
        if let Some(binary) = &self.binary {
            if binary.is_file() {
                return Ok(binary.clone());
            }
            return Err(BackendError::Unavailable(format!(
                "configured QEMU binary does not exist: {}",
                binary.display()
            )));
        }
        crate::storage::find_in_path(guest_arch.qemu_system_binary()).ok_or_else(|| {
            BackendError::Unavailable(format!(
                "{} is not on PATH",
                guest_arch.qemu_system_binary()
            ))
        })
    }
}

impl MachineBackend for QemuBackend {
    type Running = QemuRunningMachine;

    fn name(&self) -> &'static str {
        "qemu"
    }

    fn probe(&self, guest_arch: GuestArch) -> Result<BackendCapabilities, BackendError> {
        let binary = self.resolve_binary(guest_arch)?;
        let version_output = Command::new(&binary)
            .arg("--version")
            .output()
            .map_err(|error| BackendError::Unavailable(format!("{}: {error}", binary.display())))?;
        if !version_output.status.success() {
            return Err(BackendError::Unavailable(format!(
                "{} --version failed",
                binary.display()
            )));
        }
        let version = String::from_utf8_lossy(&version_output.stdout)
            .lines()
            .next()
            .unwrap_or("unknown QEMU version")
            .trim()
            .to_string();

        let accel_output = Command::new(&binary)
            .args(["-accel", "help"])
            .output()
            .map_err(|error| BackendError::Unavailable(format!("{}: {error}", binary.display())))?;
        let accelerators = format!(
            "{}{}",
            String::from_utf8_lossy(&accel_output.stdout),
            String::from_utf8_lossy(&accel_output.stderr)
        );
        let mut supported_modes = vec![ExecutionMode::Tcg];
        let mut notes = Vec::new();
        let kvm_device = Path::new("/dev/kvm");
        let host_matches = host_arch_matches(guest_arch);
        if accelerators.to_ascii_lowercase().contains("kvm") && kvm_device.exists() && host_matches
        {
            supported_modes.push(ExecutionMode::Kvm);
            notes.push("KVM is available and will be preferred by execution=auto.".to_string());
        } else if !host_matches {
            notes.push(format!(
                "KVM is not used because the guest architecture {guest_arch} differs from the host."
            ));
        } else {
            notes.push(
                "KVM is unavailable; execution falls back to TCG software emulation.".to_string(),
            );
        }
        if !accelerators.to_ascii_lowercase().contains("tcg") {
            return Err(BackendError::Unavailable(
                "this QEMU build does not list TCG acceleration".to_string(),
            ));
        }
        notes.push("TCG is software emulation and is significantly slower than KVM.".to_string());
        notes.push("QMP is exposed only through a private Unix socket.".to_string());

        Ok(BackendCapabilities {
            backend: "qemu",
            binary,
            version,
            supported_modes,
            qmp: true,
            notes,
        })
    }

    fn start(&self, request: StartRequest) -> Result<Self::Running, BackendError> {
        let capabilities = self.probe(request.config.guest_architecture)?;
        let command = self.command_for(&request, &capabilities)?;
        create_private_dir(&request.runtime_dir)?;
        if command.qmp_socket.exists() {
            return Err(BackendError::InvalidConfiguration(format!(
                "QMP socket already exists: {}",
                command.qmp_socket.display()
            )));
        }
        let stderr = File::create(&command.stderr_log)?;
        let child = Command::new(&command.program)
            .args(&command.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map_err(|error| {
                BackendError::Spawn(format!("{}: {error}", command.program.display()))
            })?;
        let pid = child.id();
        let mut running = QemuRunningMachine {
            child,
            qmp: None,
            command: command.clone(),
            pid: Some(pid),
            stopped: false,
        };

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            match QmpClient::connect(&command.qmp_socket, QMP_TIMEOUT) {
                Ok(qmp) => {
                    running.qmp = Some(qmp);
                    return Ok(running);
                }
                Err(error) => {
                    if let Some(status) = running.child.try_wait()? {
                        running.stopped = true;
                        let tail = read_tail(&command.stderr_log, 16);
                        return Err(BackendError::Spawn(format!(
                            "QEMU exited during startup with {status}: {tail}"
                        )));
                    }
                    if Instant::now() >= deadline {
                        let _ = running.stop();
                        return Err(BackendError::Timeout(format!(
                            "QMP socket {} ({error})",
                            command.qmp_socket.display()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub qmp_socket: PathBuf,
    pub serial_log: PathBuf,
    pub stderr_log: PathBuf,
    pub execution_mode: ExecutionMode,
}

impl CommandSpec {
    pub fn arg_strings(&self) -> Vec<String> {
        self.args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }
}

pub struct QemuRunningMachine {
    child: Child,
    qmp: Option<QmpClient>,
    command: CommandSpec,
    pid: Option<u32>,
    stopped: bool,
}

impl QemuRunningMachine {
    pub fn serial_log(&self) -> &Path {
        &self.command.serial_log
    }

    pub fn stderr_log(&self) -> &Path {
        &self.command.stderr_log
    }

    pub fn qmp_socket(&self) -> &Path {
        &self.command.qmp_socket
    }

    pub fn command(&self) -> &CommandSpec {
        &self.command
    }

    fn qmp(&mut self) -> Result<&mut QmpClient, BackendError> {
        self.qmp
            .as_mut()
            .ok_or_else(|| BackendError::Qmp("QMP client is not connected".to_string()))
    }

    fn wait_for_exit(&mut self, timeout: Duration) -> Result<Option<ExitStatus>, BackendError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                self.stopped = true;
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl RunningMachine for QemuRunningMachine {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn execution_mode(&self) -> ExecutionMode {
        self.command.execution_mode
    }

    fn status(&mut self) -> Result<MachineRuntimeStatus, BackendError> {
        if let Some(status) = self.child.try_wait()? {
            self.stopped = true;
            return Err(BackendError::Exited(Some(status)));
        }
        let response = match self.qmp()?.command("query-status", None) {
            Ok(response) => response,
            Err(error) => {
                if let Some(status) = self.child.try_wait()? {
                    self.stopped = true;
                    return Err(BackendError::Exited(Some(status)));
                }
                return Err(error);
            }
        };
        let status = response
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        Ok(match status {
            "running" => MachineRuntimeStatus::Running,
            "paused" => MachineRuntimeStatus::Paused,
            "shutdown" => MachineRuntimeStatus::Shutdown,
            "internal-error" => MachineRuntimeStatus::InternalError,
            _ => MachineRuntimeStatus::Unknown,
        })
    }

    fn pause(&mut self) -> Result<(), BackendError> {
        if self.stopped {
            return Err(BackendError::Qmp(
                "cannot pause a stopped machine".to_string(),
            ));
        }
        self.qmp()?.command("stop", None)?;
        Ok(())
    }

    fn resume(&mut self) -> Result<(), BackendError> {
        if self.stopped {
            return Err(BackendError::Qmp(
                "cannot resume a stopped machine".to_string(),
            ));
        }
        self.qmp()?.command("cont", None)?;
        Ok(())
    }

    fn shutdown(&mut self, timeout: Duration) -> Result<(), BackendError> {
        if self.stopped {
            return Ok(());
        }
        if self.child.try_wait()?.is_some() {
            self.stopped = true;
            return Ok(());
        }
        let _ = self.qmp()?.command("system_powerdown", None);
        if let Some(_status) = self.wait_for_exit(timeout)? {
            return Ok(());
        }
        Err(BackendError::Timeout(
            "guest did not power down before the timeout".to_string(),
        ))
    }

    fn stop(&mut self) -> Result<(), BackendError> {
        if self.stopped {
            return Ok(());
        }
        if self.child.try_wait()?.is_some() {
            self.stopped = true;
            return Ok(());
        }
        if let Some(qmp) = self.qmp.as_mut() {
            let _ = qmp.command("quit", None);
        }
        if self.wait_for_exit(Duration::from_secs(2))?.is_some() {
            return Ok(());
        }
        self.child.kill()?;
        let _ = self.child.wait()?;
        self.stopped = true;
        Ok(())
    }
}

impl Drop for QemuRunningMachine {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

struct QmpClient {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl QmpClient {
    fn connect(path: &Path, timeout: Duration) -> Result<Self, BackendError> {
        let stream = UnixStream::connect(path).map_err(|error| {
            BackendError::Qmp(format!("could not connect to {}: {error}", path.display()))
        })?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let writer = stream.try_clone()?;
        let mut client = Self {
            reader: BufReader::new(stream),
            writer,
        };
        let greeting = client.read_message()?;
        if greeting.get("QMP").is_none() {
            return Err(BackendError::Qmp("missing QMP greeting".to_string()));
        }
        client.command("qmp_capabilities", None)?;
        Ok(client)
    }

    fn command(&mut self, execute: &str, arguments: Option<Value>) -> Result<Value, BackendError> {
        let mut request = json!({"execute": execute});
        if let Some(arguments) = arguments {
            request["arguments"] = arguments;
        }
        let mut line =
            serde_json::to_vec(&request).map_err(|error| BackendError::Qmp(error.to_string()))?;
        line.push(b'\n');
        self.writer.write_all(&line)?;
        self.writer.flush()?;
        loop {
            let message = self.read_message()?;
            if message.get("event").is_some() {
                continue;
            }
            if let Some(error) = message.get("error") {
                let description = error
                    .get("desc")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown QMP error");
                return Err(BackendError::Qmp(description.to_string()));
            }
            return message
                .get("return")
                .cloned()
                .ok_or_else(|| BackendError::Qmp("QMP response has no return value".to_string()));
        }
    }

    fn read_message(&mut self) -> Result<Value, BackendError> {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line)?;
        if read == 0 {
            return Err(BackendError::Qmp("QMP connection closed".to_string()));
        }
        serde_json::from_str(&line).map_err(|error| BackendError::Qmp(error.to_string()))
    }
}

fn push(args: &mut Vec<OsString>, value: impl Into<OsString>) {
    args.push(value.into());
}

fn push_pair(args: &mut Vec<OsString>, flag: impl Into<OsString>, value: impl Into<OsString>) {
    push(args, flag);
    push(args, value);
}

fn add_display(args: &mut Vec<OsString>, config: &MachineConfig) -> Result<(), BackendError> {
    match &config.display {
        DisplayConfig::Headless => push_pair(args, "-display", "none"),
        DisplayConfig::Vnc { bind, .. } => {
            let display = config.display.vnc_display_number().ok_or_else(|| {
                BackendError::InvalidConfiguration(
                    "VNC display port has no QEMU display number".to_string(),
                )
            })?;
            push_pair(args, "-display", format!("vnc={bind}:{display}"));
            push_pair(args, "-device", "qemu-xhci");
            push_pair(args, "-device", "usb-kbd");
            push_pair(args, "-device", "usb-tablet");
        }
    }
    Ok(())
}

fn add_gpu(args: &mut Vec<OsString>, config: &MachineConfig) {
    if !config.gpu.enabled {
        return;
    }
    let device = match config.guest_architecture {
        GuestArch::X86_64 => "virtio-vga",
        GuestArch::Aarch64 => "virtio-gpu-pci",
    };
    push_pair(args, "-device", device);
}

fn add_disk(args: &mut Vec<OsString>, disk: &Path, config: &MachineConfig) {
    push_pair(
        args,
        "-drive",
        format!(
            "file={},if=virtio,format={},cache=writeback",
            disk.display(),
            config.storage.disk.format.qemu_name()
        ),
    );
}

fn add_install_boot(args: &mut Vec<OsString>, install: &InstallBoot) {
    push_pair(args, "-kernel", install.kernel.display().to_string());
    push_pair(args, "-initrd", install.initrd.display().to_string());
    push_pair(args, "-append", install.cmdline.clone());
    push_pair(args, "-boot", "order=c,menu=off");
}

fn add_boot_source(args: &mut Vec<OsString>, config: &MachineConfig) -> Result<(), BackendError> {
    use crate::guest::BootSource;
    match &config.guest.boot_source {
        BootSource::Iso { path, .. } => {
            push_pair(args, "-cdrom", path.display().to_string());
            push_pair(args, "-boot", "order=d,menu=off");
        }
        BootSource::Disk { path, .. } => {
            if path != &config.storage.disk.path {
                push_pair(
                    args,
                    "-drive",
                    format!("file={},if=virtio,format=raw,readonly=on", path.display()),
                );
            }
            push_pair(args, "-boot", "order=c,menu=off");
        }
        BootSource::Kernel {
            kernel,
            initrd,
            cmdline,
        } => {
            push_pair(args, "-kernel", kernel.path.display().to_string());
            if let Some(initrd) = initrd {
                push_pair(args, "-initrd", initrd.path.display().to_string());
            }
            push_pair(args, "-append", cmdline.clone());
            push_pair(args, "-boot", "order=c,menu=off");
        }
    }
    Ok(())
}

fn add_firmware(args: &mut Vec<OsString>, config: &MachineConfig) -> Result<(), BackendError> {
    if let FirmwareConfig::Uefi { code, vars } = &config.firmware {
        if !code.is_file() || !vars.is_file() {
            return Err(BackendError::InvalidConfiguration(
                "UEFI code and vars files must exist".to_string(),
            ));
        }
        push_pair(
            args,
            "-drive",
            format!("if=pflash,format=raw,readonly=on,file={}", code.display()),
        );
        push_pair(
            args,
            "-drive",
            format!("if=pflash,format=raw,file={}", vars.display()),
        );
    }
    Ok(())
}

fn add_network(args: &mut Vec<OsString>, config: &MachineConfig) -> Result<(), BackendError> {
    let plan = crate::network::NetworkManager::plan(&config.network)
        .map_err(|error| BackendError::InvalidConfiguration(error.to_string()))?;
    if plan.isolated {
        push_pair(args, "-nic", "none");
    }
    if let Some(netdev) = plan.netdev {
        push_pair(args, "-netdev", netdev);
    }
    if let Some(device) = plan.device {
        push_pair(args, "-device", device);
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<(), BackendError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(BackendError::InvalidConfiguration(format!(
                "runtime directory is a symbolic link: {}",
                path.display()
            )));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(BackendError::InvalidConfiguration(format!(
                "runtime path is not a directory: {}",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
        }
        Err(error) => return Err(BackendError::Io(error)),
    }
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

fn read_tail(path: &Path, lines: usize) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let content = std::io::read_to_string(file).unwrap_or_default();
    let tail: Vec<&str> = content.lines().rev().take(lines).collect();
    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
}

fn host_arch_matches(guest: GuestArch) -> bool {
    matches!(
        (guest, std::env::consts::ARCH),
        (GuestArch::X86_64, "x86_64") | (GuestArch::Aarch64, "aarch64")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        BackendConfig, BackendKind, CpuTopology, DiskFormat, DiskSpec, DisplayConfig,
        ExecutionPreference, FirmwareConfig, GpuConfig, MemoryConfig, NetworkConfig, PortProtocol,
        StorageConfig, MACHINE_SCHEMA,
    };
    use crate::guest::GuestOsProfile;

    fn request() -> StartRequest {
        StartRequest {
            config: MachineConfig {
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
                    execution: ExecutionPreference::Tcg,
                },
            },
            disk_path: "/tmp/test.raw".into(),
            runtime_dir: "/tmp/angius-test-runtime".into(),
            install: None,
        }
    }

    fn capabilities() -> BackendCapabilities {
        BackendCapabilities {
            backend: "qemu",
            binary: "/usr/bin/qemu-system-x86_64".into(),
            version: "test".to_string(),
            supported_modes: vec![ExecutionMode::Tcg],
            qmp: true,
            notes: Vec::new(),
        }
    }

    #[test]
    fn command_uses_private_qmp_and_no_display() {
        let spec = QemuBackend::discover()
            .command_for(&request(), &capabilities())
            .unwrap();
        let args = spec.arg_strings();
        assert!(args.contains(&"-display".to_string()));
        assert!(args.contains(&"none".to_string()));
        assert!(args.contains(&"-qmp".to_string()));
        assert!(args.iter().any(|arg| arg.starts_with("unix:")));
        assert!(args.iter().any(|arg| arg.contains("accel=tcg")));
        assert!(!args.iter().any(|arg| arg.contains("tcp:")));
    }

    #[test]
    fn install_boot_uses_kernel_and_preseed_url() {
        let mut request = request();
        request.install = Some(InstallBoot {
            kernel: "/tmp/linux".into(),
            initrd: "/tmp/initrd.gz".into(),
            cmdline: "auto=true preseed/url=http://10.0.2.2:4567/preseed.cfg".to_string(),
        });
        let spec = QemuBackend::discover()
            .command_for(&request, &capabilities())
            .unwrap();
        let args = spec.arg_strings();
        assert!(args.contains(&"-kernel".to_string()));
        assert!(args.contains(&"/tmp/linux".to_string()));
        assert!(args.contains(&"-initrd".to_string()));
        assert!(args.contains(&"/tmp/initrd.gz".to_string()));
        assert!(args.iter().any(|arg| arg.contains("preseed/url=")));
        assert!(!args.contains(&"-cdrom".to_string()));
    }

    #[test]
    fn user_network_is_virtio_and_loopback_only() {
        let mut request = request();
        request.config.network = NetworkConfig::User {
            host_forwards: vec![crate::config::PortForward {
                host_address: "127.0.0.1".to_string(),
                host_port: 2222,
                guest_port: 22,
                protocol: PortProtocol::Tcp,
            }],
        };
        let spec = QemuBackend::discover()
            .command_for(&request, &capabilities())
            .unwrap();
        let args = spec.arg_strings();
        assert!(args.iter().any(|arg| arg.contains("virtio-net-pci")));
        assert!(args.iter().any(|arg| arg.contains("127.0.0.1:2222-:22")));
    }

    #[test]
    fn explicit_kvm_is_rejected_when_not_probed() {
        let mut request = request();
        request.config.backend.execution = ExecutionPreference::Kvm;
        assert!(matches!(
            QemuBackend::discover().command_for(&request, &capabilities()),
            Err(BackendError::UnsupportedExecutionMode(_))
        ));
    }

    #[test]
    fn missing_binary_is_reported_as_unavailable() {
        assert!(matches!(
            QemuBackend::new("/definitely/not/qemu").probe(GuestArch::X86_64),
            Err(BackendError::Unavailable(_))
        ));
    }

    #[test]
    fn vnc_adds_loopback_display_gpu_and_input_devices() {
        let mut request = request();
        request.config.gpu = GpuConfig::software(256 * 1024 * 1024);
        request.config.display = DisplayConfig::Vnc {
            bind: "127.0.0.1".to_string(),
            port: 5905,
        };
        let spec = QemuBackend::discover()
            .command_for(&request, &capabilities())
            .unwrap();
        let args = spec.arg_strings();
        assert!(args.iter().any(|arg| arg == "vnc=127.0.0.1:5"));
        assert!(!args
            .windows(2)
            .any(|pair| pair[0] == "-display" && pair[1] == "none"));
        assert!(args.iter().any(|arg| arg == "virtio-vga"));
        assert!(args.iter().any(|arg| arg == "qemu-xhci"));
        assert!(args.iter().any(|arg| arg == "usb-kbd"));
        assert!(args.iter().any(|arg| arg == "usb-tablet"));
    }

    #[test]
    fn enabled_gpu_adds_a_virtio_display_adapter_in_headless_mode() {
        let mut request = request();
        request.config.gpu = GpuConfig::software(256 * 1024 * 1024);
        let spec = QemuBackend::discover()
            .command_for(&request, &capabilities())
            .unwrap();
        let args = spec.arg_strings();
        assert!(args.iter().any(|arg| arg == "virtio-vga"));
        assert!(args.iter().any(|arg| arg == "none"));
    }

    #[test]
    fn allocated_memory_requests_preallocation() {
        let spec = QemuBackend::discover()
            .command_for(&request(), &capabilities())
            .unwrap();
        assert!(spec.arg_strings().contains(&"-mem-prealloc".to_string()));
    }
}
