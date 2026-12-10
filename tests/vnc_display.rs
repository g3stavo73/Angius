// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use angius::backend::{MachineBackend, QemuBackend, RunningMachine, StartRequest};
use angius::config::{
    BackendConfig, BackendKind, CpuTopology, DiskFormat, DiskSpec, DisplayConfig,
    ExecutionPreference, FirmwareConfig, GpuConfig, GuestArch, MachineConfig, MemoryBacking,
    MemoryConfig, NetworkConfig, StorageConfig, MACHINE_SCHEMA,
};
use angius::guest::{BootSource, GuestOsProfile};

fn free_vnc_port() -> Option<u16> {
    (5900..=5999).find(|&port| TcpListener::bind(("127.0.0.1", port)).is_ok())
}

fn machine_config(disk: &Path, port: u16) -> MachineConfig {
    let mut guest = GuestOsProfile::generic_linux_iso(
        "test-linux",
        "test",
        GuestArch::X86_64,
        disk,
        "0".repeat(64),
    );
    guest.boot_source = BootSource::Disk {
        path: disk.to_path_buf(),
        sha256: None,
    };
    MachineConfig {
        schema: MACHINE_SCHEMA.to_string(),
        id: "vnc-test".to_string(),
        name: "VNC display test".to_string(),
        guest_architecture: GuestArch::X86_64,
        guest,
        cpu: CpuTopology {
            sockets: 1,
            cores_per_socket: 1,
            threads_per_core: 1,
        },
        memory: MemoryConfig {
            guest_bytes: 128 * 1024 * 1024,
            backing: MemoryBacking::Allocated,
            alignment_bytes: 4096,
        },
        gpu: GpuConfig::software(64 * 1024 * 1024),
        storage: StorageConfig {
            disk: DiskSpec {
                path: disk.to_path_buf(),
                size_bytes: 64 * 1024 * 1024,
                format: DiskFormat::Raw,
            },
        },
        network: NetworkConfig::disabled(),
        display: DisplayConfig::Vnc {
            bind: "127.0.0.1".to_string(),
            port,
        },
        firmware: FirmwareConfig::Bios,
        backend: BackendConfig {
            kind: BackendKind::Qemu,
            execution: ExecutionPreference::Tcg,
        },
    }
}

#[test]
fn qemu_serves_a_loopback_vnc_display() {
    let backend = QemuBackend::discover();
    let capabilities = match backend.probe(GuestArch::X86_64) {
        Ok(capabilities) => capabilities,
        Err(error) => {
            eprintln!("skipping VNC test: QEMU is unavailable: {error}");
            return;
        }
    };
    let Some(port) = free_vnc_port() else {
        eprintln!("skipping VNC test: no free VNC port in 5900..5999");
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let disk = directory.path().join("guest.raw");
    std::fs::write(&disk, []).unwrap();
    let config = machine_config(&disk, port);
    let request = StartRequest {
        config,
        disk_path: disk.clone(),
        runtime_dir: directory.path().join("runtime"),
        install: None,
    };

    let mut running = backend
        .start(request)
        .expect("QEMU must start with a loopback VNC display and virtio-vga");
    let address = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect_timeout(&address.parse().unwrap(), Duration::from_secs(2))
        .expect("QEMU must accept a VNC connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut banner = [0u8; 12];
    stream
        .read_exact(&mut banner)
        .expect("QEMU VNC must send an RFB protocol banner");
    let _ = running.stop();
    assert!(
        banner.starts_with(b"RFB "),
        "QEMU VNC banner is not RFB: {:?}; version {} modes {:?}",
        String::from_utf8_lossy(&banner),
        capabilities.version,
        capabilities.supported_modes
    );
}
