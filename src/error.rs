// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::path::PathBuf;

/// Result type used by the public Angius API.
pub type Result<T> = std::result::Result<T, AngiusError>;

#[derive(Debug, thiserror::Error)]
pub enum AngiusError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Guest(#[from] GuestError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    AvanT(#[from] AvanTError),
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error("invalid machine state transition: {from} -> {to}")]
    InvalidTransition { from: String, to: String },
    #[error("machine is not in the required state: {0}")]
    WrongState(String),
    #[error("machine configuration was rejected: {0}")]
    Rejected(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("unsupported machine schema '{0}'")]
    UnsupportedSchema(String),
    #[error("invalid machine id '{0}'; use ASCII letters, digits, '-', '_' or '.'")]
    InvalidMachineId(String),
    #[error("invalid field '{field}': {reason}")]
    InvalidField { field: &'static str, reason: String },
    #[error("guest architecture {guest} does not match profile architecture {profile}")]
    ArchitectureMismatch { guest: String, profile: String },
    #[error("requested feature is not supported: {0}")]
    Unsupported(String),
    #[error("invalid path '{path}': {reason}")]
    InvalidPath { path: PathBuf, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum GuestError {
    #[error("guest artifact does not exist: {0}")]
    MissingArtifact(PathBuf),
    #[error("guest artifact is not a regular file: {0}")]
    NotAFile(PathBuf),
    #[error("guest artifact requires a SHA-256 checksum: {0}")]
    ChecksumRequired(PathBuf),
    #[error(
        "guest artifact checksum does not match for {path}: expected {expected}, got {actual}"
    )]
    ChecksumMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    #[error("invalid SHA-256 checksum '{0}'")]
    InvalidChecksum(String),
    #[error("guest profile is invalid: {0}")]
    InvalidProfile(String),
    #[error("guest profile requires {0}, but the machine does not provide it")]
    MissingRequirement(String),
    #[error("unsupported guest boot source: {0}")]
    UnsupportedBootSource(String),
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("disk path already exists and overwrite was not requested: {0}")]
    AlreadyExists(PathBuf),
    #[error("invalid disk path '{path}': {reason}")]
    InvalidPath { path: PathBuf, reason: String },
    #[error("disk size {size} bytes is too small; minimum is {minimum} bytes")]
    DiskTooSmall { size: u64, minimum: u64 },
    #[error("disk format {0} requires the 'qemu-img' executable")]
    QemuImgMissing(String),
    #[error("qemu-img failed: {0}")]
    QemuImgFailed(String),
    #[error("I/O error for {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum AvanTError {
    #[error("AvanT native library was not found; searched: {0:?}")]
    LibraryNotFound(Vec<PathBuf>),
    #[error("could not load the AvanT native library: {0}")]
    Load(String),
    #[error("AvanT C ABI version mismatch: Angius expects {expected}, library reports {found}")]
    AbiMismatch { expected: u32, found: u32 },
    #[error("AvanT call failed with {status}: {message}")]
    NativeStatus {
        status: AvanTStatus,
        message: String,
    },
    #[error("AvanT returned no JSON report")]
    MissingReport,
    #[error("AvanT returned malformed JSON: {0}")]
    InvalidReport(String),
    #[error("AvanT provider is not available: {0}")]
    Unavailable(String),
}

/// Values from `avant_status` in `include/avant/capi/avant.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum AvanTStatus {
    Ok = 0,
    InvalidArgument = 1,
    Unsupported = 2,
    NotFound = 3,
    ResourceExhausted = 4,
    Unavailable = 5,
    Internal = 6,
    VersionMismatch = 7,
}

impl AvanTStatus {
    pub fn from_i32(value: i32) -> Self {
        match value {
            0 => Self::Ok,
            1 => Self::InvalidArgument,
            2 => Self::Unsupported,
            3 => Self::NotFound,
            4 => Self::ResourceExhausted,
            5 => Self::Unavailable,
            6 => Self::Internal,
            7 => Self::VersionMismatch,
            _ => Self::Internal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::InvalidArgument => "invalid_argument",
            Self::Unsupported => "unsupported",
            Self::NotFound => "not_found",
            Self::ResourceExhausted => "resource_exhausted",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
            Self::VersionMismatch => "version_mismatch",
        }
    }
}

impl std::fmt::Display for AvanTStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("machine backend is unavailable: {0}")]
    Unavailable(String),
    #[error("execution mode {0} is not supported by this backend")]
    UnsupportedExecutionMode(String),
    #[error("backend configuration is invalid: {0}")]
    InvalidConfiguration(String),
    #[error("failed to start the backend: {0}")]
    Spawn(String),
    #[error("QMP protocol error: {0}")]
    Qmp(String),
    #[error("timed out waiting for {0}")]
    Timeout(String),
    #[error("backend process exited unexpectedly with status {0:?}")]
    Exited(Option<std::process::ExitStatus>),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported feature: {0}")]
    Unsupported(String),
}
