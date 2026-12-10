// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod support;

use angius::ahr::AhrDocument;
use angius::avant::{AvanTProvider, NativeAvanTProvider, EXPECTED_ABI_VERSION};
use angius::config::GpuConfig;
use angius::error::AvanTError;
use std::path::Path;

#[test]
fn native_avant_provider_validates_and_builds_ahr() {
    let configured = std::env::var_os("AVANT_CAPI_LIB_DIR").is_some()
        || std::env::var_os("AVANT_LIBRARY_PATH").is_some();
    if !configured {
        eprintln!("skipping native AvanT test: set AVANT_CAPI_LIB_DIR or AVANT_LIBRARY_PATH");
        return;
    }
    let provider = NativeAvanTProvider::load(None).expect("load native AvanT provider");
    assert_eq!(provider.abi_version().unwrap(), EXPECTED_ABI_VERSION);
    assert!(!provider.version_string().is_empty());
    assert!(provider
        .version_json()
        .unwrap()
        .contains("avant.version/v1"));

    let capabilities = provider.capabilities().unwrap();
    assert!(capabilities.logical_cores > 0);
    assert!(capabilities.memory_total_bytes > 0);
    assert_eq!(
        capabilities.has_physical_gpu(),
        capabilities.physical_gpu_count > 0
    );
    assert!(capabilities
        .capabilities_json
        .contains("avant.capabilities/v1"));
    assert!(capabilities.devices_json.contains("avant.device/v1"));

    let directory = tempfile::tempdir().unwrap();
    let iso = directory.path().join("test.iso");
    std::fs::write(
        &iso,
        b"not a real ISO; AvanT only needs the AHNR specification",
    )
    .unwrap();
    let config = support::machine_config(directory.path(), &iso, None, 256 * 1024 * 1024);
    let document = AhrDocument::from_machine(&config)
        .unwrap()
        .to_json()
        .unwrap();

    let validation = provider.validate_ahr(&document).unwrap();
    assert!(validation.valid, "{}", validation.report_json);

    let build = provider.build_ahr(&document).unwrap();
    assert!(build.accepted, "{}", build.report_json);
    let machine = build.machine.expect("accepted build must own a machine");
    let capacity = machine.capacity_json().unwrap();
    assert!(capacity.contains("avant.ahr-capacity/v1"), "{capacity}");
    assert!(capacity.contains("\"host\""), "{capacity}");
    assert!(capacity.contains("\"artificial\""), "{capacity}");
    assert!(capacity.contains("\"backed\""), "{capacity}");
    let report = machine.report_json().unwrap();
    assert!(report.contains("avant.ahr-build/v1"), "{report}");
}

#[test]
fn native_avant_provider_accepts_a_software_gpu() {
    let configured = std::env::var_os("AVANT_CAPI_LIB_DIR").is_some()
        || std::env::var_os("AVANT_LIBRARY_PATH").is_some();
    if !configured {
        eprintln!(
            "skipping native software-GPU test: set AVANT_CAPI_LIB_DIR or AVANT_LIBRARY_PATH"
        );
        return;
    }
    let provider = NativeAvanTProvider::load(None).expect("load native AvanT provider");
    let directory = tempfile::tempdir().unwrap();
    let iso = directory.path().join("test.iso");
    std::fs::write(&iso, b"not a real ISO").unwrap();
    let mut config = support::machine_config(directory.path(), &iso, None, 256 * 1024 * 1024);
    config.gpu = GpuConfig::software(64 * 1024 * 1024);
    let document = AhrDocument::from_machine(&config)
        .unwrap()
        .to_json()
        .unwrap();
    let validation = provider.validate_ahr(&document).unwrap();
    assert!(validation.valid, "{}", validation.report_json);
    let build = provider.build_ahr(&document).unwrap();
    assert!(build.accepted, "{}", build.report_json);
    let capacity = build.machine.unwrap().capacity_json().unwrap();
    assert!(capacity.contains("vram_bytes"), "{capacity}");
    assert!(capacity.contains("\"artificial\""), "{capacity}");
}

#[test]
fn missing_native_library_is_a_typed_error() {
    match NativeAvanTProvider::load(Some(Path::new("/definitely/not/libavant.so"))) {
        Err(AvanTError::LibraryNotFound(candidates)) => {
            assert_eq!(candidates, vec![Path::new("/definitely/not/libavant.so")]);
        }
        other => panic!("unexpected result: {other:?}"),
    }
}
