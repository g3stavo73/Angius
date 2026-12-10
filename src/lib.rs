// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

//! Angius is a virtual computer environment powered by AvanT AHNR.
//!
//! Angius owns the machine lifecycle, guest profile, storage, networking and
//! QEMU backend. AvanT owns the artificial CPU, RAM, software-GPU and resource
//! accounting model. The two communicate through AvanT's versioned C ABI.

pub mod ahr;
pub mod avant;
pub mod backend;
pub mod config;
pub mod error;
pub mod guest;
pub mod install;
pub mod manager;
pub mod network;
pub mod storage;

pub use avant::{AvanTProvider as AvanTHardwareProvider, NativeAvanTProvider};
pub use backend::{MachineBackend, QemuBackend, RunningMachine};
pub use config::MachineConfig;
pub use error::{AngiusError, Result};
pub use guest::{GuestManager, GuestOsProfile};
pub use install::{DebianInstallPlan, DebianPreseed, PreseedServer};
pub use manager::{BootVerification, InstallOutcome, MachineManager, MachineState, MachineStatus};
pub use network::NetworkManager;
pub use storage::StorageManager;
