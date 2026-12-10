// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod support;

use std::path::PathBuf;
use std::time::Duration;

use angius::avant::NativeAvanTProvider;
use angius::backend::QemuBackend;
use angius::config::{
    DiskFormat, DiskSpec, GuestArch, MemoryBacking, NetworkConfig, StorageConfig,
};
use angius::guest::{Artifact, BootSource, GuestManager, GuestOsProfile};
use angius::install::{DebianInstallPlan, DebianPreseed};
use angius::manager::{MachineManager, MachineState};
use angius::storage::StorageManager;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

#[test]
fn debian_installs_and_boots_when_artifacts_are_configured() {
    let Some(kernel) = env_path("ANGIUS_TEST_DEBIAN_KERNEL") else {
        eprintln!("skipping Debian install test: set ANGIUS_TEST_DEBIAN_KERNEL");
        return;
    };
    let Some(initrd) = env_path("ANGIUS_TEST_DEBIAN_INITRD") else {
        eprintln!("skipping Debian install test: set ANGIUS_TEST_DEBIAN_INITRD");
        return;
    };
    if std::env::var_os("AVANT_CAPI_LIB_DIR").is_none()
        && std::env::var_os("AVANT_LIBRARY_PATH").is_none()
    {
        eprintln!("skipping Debian install test: set AVANT_CAPI_LIB_DIR or AVANT_LIBRARY_PATH");
        return;
    }
    let password_hash = std::env::var("ANGIUS_TEST_DEBIAN_PASSWORD_HASH")
        .expect("ANGIUS_TEST_DEBIAN_PASSWORD_HASH must be a crypt(3) hash");
    let directory = tempfile::tempdir().unwrap();
    let mut config = support::machine_config(directory.path(), &kernel, None, 1024 * 1024 * 1024);
    config.id = "debian-install".to_string();
    config.name = "debian install".to_string();
    config.guest = GuestOsProfile::generic_linux_iso(
        "debian",
        "test",
        GuestArch::X86_64,
        &kernel,
        "0".repeat(64),
    );
    config.guest.boot_source = BootSource::Kernel {
        kernel: Artifact {
            path: kernel.clone(),
            sha256: None,
        },
        initrd: Some(Artifact {
            path: initrd.clone(),
            sha256: None,
        }),
        cmdline: String::new(),
    };
    config.storage = StorageConfig {
        disk: DiskSpec {
            path: directory.path().join("debian.raw"),
            size_bytes: 8 * 1024 * 1024 * 1024,
            format: DiskFormat::Raw,
        },
    };
    config.memory.backing = MemoryBacking::Allocated;
    config.network = NetworkConfig::User {
        host_forwards: Vec::new(),
    };

    let provider = NativeAvanTProvider::load(None).expect("native AvanT provider");
    let mut machine = MachineManager::with_components(
        config,
        provider,
        QemuBackend::discover(),
        StorageManager::discover(),
        GuestManager::new(true),
        directory.path().join("runtime"),
    )
    .unwrap();

    machine.validate().unwrap();
    machine.create().unwrap();
    let preseed = DebianPreseed::new(
        "angius",
        password_hash.clone(),
        "angius",
        password_hash,
        "/dev/vda",
    );
    let plan = DebianInstallPlan::new("12", GuestArch::X86_64, kernel, initrd, preseed);
    let outcome = machine
        .install_debian(&plan, Duration::from_secs(45 * 60))
        .expect("Debian installer must finish with its serial marker");
    assert!(outcome.install_marker_observed);
    assert_eq!(machine.state(), MachineState::InstalledUnverified);
    eprintln!(
        "Debian installer finished; install marker observed in {}",
        outcome.serial_log.display()
    );

    let verification = machine
        .verify_installed_boot(Duration::from_secs(10 * 60))
        .expect("installed Debian guest must write its first-boot marker");
    assert!(verification.boot_marker_observed);
    assert_eq!(machine.state(), MachineState::InstalledVerified);
    eprintln!(
        "installed Debian guest booted; boot marker observed in {}",
        verification.serial_log.display()
    );
    assert!(machine.status().unwrap().install_verified);

    machine.stop().unwrap();
    machine.release().unwrap();
}
