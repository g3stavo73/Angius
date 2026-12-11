// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use angius::avant::NativeAvanTProvider;
use angius::backend::{MachineBackend, QemuBackend};
use angius::config::GuestArch;
use angius::guest::GuestManager;
use angius::manager::{MachineManager, MachineState};
use angius::storage::StorageManager;
use serde_json::json;

fn wait_for_boot(path: &Path, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Some(line) = content.lines().find(|line| {
                line.contains("Welcome to Alpine Linux")
                    || line.contains("Kernel ")
                    || line.contains("login:")
            }) {
                return Some(line.to_string());
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn cpu_model() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|content| {
            content.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == "model name").then(|| value.trim().to_string())
            })
        })
        .unwrap_or_else(|| "unknown".to_string())
}

#[test]
#[ignore = "requires ANGIUS_TEST_ISO, its SHA-256, a built AvanT C ABI, and QEMU"]
fn reference_guest_boot_performance() {
    let iso = std::env::var_os("ANGIUS_TEST_ISO")
        .expect("ANGIUS_TEST_ISO must point at a bootable Linux ISO");
    let checksum = std::env::var("ANGIUS_TEST_ISO_SHA256")
        .expect("ANGIUS_TEST_ISO_SHA256 must contain the ISO checksum");
    let backend = QemuBackend::discover();
    let capabilities = backend
        .probe(GuestArch::X86_64)
        .expect("QEMU must be installed for the reference workload");

    let directory = tempfile::tempdir().unwrap();
    let iso = Path::new(&iso);
    let config = support::machine_config(directory.path(), iso, Some(checksum), 512 * 1024 * 1024);

    let provider_start = Instant::now();
    let provider = NativeAvanTProvider::load(None).expect("native AvanT provider");
    let provider_load_us = provider_start.elapsed().as_micros();

    let mut manager = MachineManager::with_components(
        config,
        provider,
        backend,
        StorageManager::discover(),
        GuestManager::default(),
        directory.path().join("runtime"),
    )
    .unwrap();

    let validate_start = Instant::now();
    manager.validate().unwrap();
    let validate_us = validate_start.elapsed().as_micros();

    let create_start = Instant::now();
    manager.create().unwrap();
    let create_us = create_start.elapsed().as_micros();

    let start_start = Instant::now();
    manager.start().unwrap();
    let start_us = start_start.elapsed().as_micros();
    assert_eq!(manager.state(), MachineState::Running);

    let status_start = Instant::now();
    let status = manager.status().unwrap();
    let status_us = status_start.elapsed().as_micros();
    let serial = status.serial_log.clone().expect("serial log path");
    let execution_mode = status.execution_mode.map(|mode| mode.name().to_string());
    assert_eq!(status.state, MachineState::Running);

    let boot_marker = wait_for_boot(&serial, Duration::from_secs(120))
        .expect("guest did not produce a boot marker");
    let boot_to_marker_ms = start_start.elapsed().as_millis();

    let shutdown_start = Instant::now();
    let graceful = manager.shutdown(Duration::from_secs(5));
    if graceful.is_err() {
        manager.stop().unwrap();
    }
    let shutdown_ms = shutdown_start.elapsed().as_millis();
    assert_eq!(manager.state(), MachineState::Stopped);
    manager.release().unwrap();

    let report = json!({
        "schema": "angius.performance/v1",
        "workload": "alpine-3.22.2-cold-boot",
        "guest": "Alpine Linux 3.22.2 x86_64",
        "backend": "qemu",
        "execution_mode": execution_mode,
        "qemu_version": capabilities.version,
        "host": {
            "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "cpu_model": cpu_model(),
            "logical_cores": std::thread::available_parallelism()
                .map(|value| value.get())
                .unwrap_or(0),
        },
        "configuration": {
            "vcpus": 2,
            "memory_bytes": 512 * 1024 * 1024,
            "disk_bytes": 512 * 1024 * 1024,
            "disk_format": "raw",
            "network": "disabled",
            "display": "headless",
            "firmware": "bios",
            "execution": "tcg",
        },
        "timings": {
            "provider_load_us": provider_load_us,
            "validate_us": validate_us,
            "create_us": create_us,
            "start_us": start_us,
            "status_us": status_us,
            "boot_to_marker_ms": boot_to_marker_ms,
            "shutdown_ms": shutdown_ms,
        },
        "boot_marker_observed": true,
        "boot_marker": boot_marker,
        "serial_log": serial.display().to_string(),
    });

    let output = serde_json::to_string_pretty(&report).unwrap();
    if let Some(path) = std::env::var_os("ANGIUS_PERF_OUT") {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, format!("{output}\n")).unwrap();
        eprintln!("performance report: {}", path.display());
    } else {
        println!("{output}");
    }
}
