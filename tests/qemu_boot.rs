// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use angius::avant::NativeAvanTProvider;
use angius::backend::{MachineBackend, QemuBackend};
use angius::config::GuestArch;
use angius::guest::GuestManager;
use angius::manager::{MachineManager, MachineState};
use angius::storage::StorageManager;

fn wait_for_boot(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(content) = std::fs::read_to_string(path) {
            if content.contains("Welcome to Alpine Linux")
                || content.contains("Kernel ")
                || content.contains("login:")
            {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

#[test]
#[ignore = "requires ANGIUS_TEST_ISO, its SHA-256, a built AvanT C ABI, and QEMU"]
fn qemu_boots_a_real_linux_guest_when_configured() {
    let iso = std::env::var_os("ANGIUS_TEST_ISO")
        .expect("ANGIUS_TEST_ISO must point at a bootable Linux ISO");
    let checksum = std::env::var("ANGIUS_TEST_ISO_SHA256")
        .expect("ANGIUS_TEST_ISO_SHA256 must contain the ISO checksum");
    let backend = QemuBackend::discover();
    let capabilities = backend
        .probe(GuestArch::X86_64)
        .expect("QEMU must be installed for the real boot test");
    eprintln!(
        "QEMU {}; modes: {:?}; notes: {:?}",
        capabilities.version, capabilities.supported_modes, capabilities.notes
    );

    let directory = tempfile::tempdir().unwrap();
    let iso = Path::new(&iso);
    let config = support::machine_config(directory.path(), iso, Some(checksum), 512 * 1024 * 1024);
    let provider = NativeAvanTProvider::load(None).expect("native AvanT provider");
    let mut manager = MachineManager::with_components(
        config,
        provider,
        backend,
        StorageManager::discover(),
        GuestManager::default(),
        directory.path().join("runtime"),
    )
    .unwrap();

    manager.validate().unwrap();
    manager.create().unwrap();
    manager.start().unwrap();
    assert_eq!(manager.state(), MachineState::Running);
    let status = manager.status().unwrap();
    assert_eq!(status.state, MachineState::Running);
    let serial = status.serial_log.expect("serial log path");
    assert!(
        wait_for_boot(&serial, Duration::from_secs(90)),
        "guest did not produce a boot marker in {}",
        serial.display()
    );
    eprintln!("guest boot marker found in {}", serial.display());

    let graceful = manager.shutdown(Duration::from_secs(5));
    if graceful.is_err() {
        eprintln!("graceful shutdown did not complete; forcing stop");
        manager.stop().unwrap();
    }
    assert_eq!(manager.state(), MachineState::Stopped);
    manager.release().unwrap();
}
