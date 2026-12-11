// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod support;

use angius::backend::{
    MachineBackend, MachineRuntimeStatus, QemuBackend, RunningMachine, StartRequest,
};
use angius::config::GuestArch;
use angius::guest::BootSource;

#[test]
#[ignore = "requires QEMU and a loopback-capable build"]
fn qemu_pause_and_resume_are_real_qmp_operations() {
    let backend = QemuBackend::discover();
    let _capabilities = backend
        .probe(GuestArch::X86_64)
        .expect("QEMU must be installed for the pause/resume test");
    let directory = tempfile::tempdir().unwrap();
    let disk = directory.path().join("guest.raw");
    std::fs::write(&disk, []).unwrap();
    let mut config = support::machine_config(directory.path(), &disk, None, 128 * 1024 * 1024);
    config.guest.boot_source = BootSource::Disk {
        path: disk.clone(),
        sha256: None,
    };
    let request = StartRequest {
        config,
        disk_path: disk,
        runtime_dir: directory.path().join("runtime"),
        install: None,
    };

    let mut running = backend.start(request).expect("QEMU must start");
    assert_eq!(
        running.status().expect("QMP status must answer"),
        MachineRuntimeStatus::Running
    );
    running.pause().expect("QMP stop must pause the guest");
    assert_eq!(
        running
            .status()
            .expect("QMP status must answer after pause"),
        MachineRuntimeStatus::Paused
    );
    running.resume().expect("QMP cont must resume the guest");
    assert_eq!(
        running
            .status()
            .expect("QMP status must answer after resume"),
        MachineRuntimeStatus::Running
    );
    let _ = running.stop();
}
