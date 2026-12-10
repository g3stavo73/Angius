// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::{DiskFormat, DiskSpec, MIN_DISK_BYTES};
use crate::error::StorageError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInfo {
    pub path: PathBuf,
    pub format: DiskFormat,
    pub virtual_size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct StorageManager {
    qemu_img: Option<PathBuf>,
}

impl Default for StorageManager {
    fn default() -> Self {
        Self::discover()
    }
}

impl StorageManager {
    pub fn new(qemu_img: Option<PathBuf>) -> Self {
        Self { qemu_img }
    }

    pub fn discover() -> Self {
        Self {
            qemu_img: find_in_path("qemu-img"),
        }
    }

    pub fn qemu_img(&self) -> Option<&Path> {
        self.qemu_img.as_deref()
    }

    /// Creates a disk only when the destination does not already exist unless
    /// `overwrite` is explicitly true.
    pub fn create_disk(&self, spec: &DiskSpec, overwrite: bool) -> Result<DiskInfo, StorageError> {
        validate_disk_path(&spec.path, overwrite)?;
        if spec.size_bytes < MIN_DISK_BYTES {
            return Err(StorageError::DiskTooSmall {
                size: spec.size_bytes,
                minimum: MIN_DISK_BYTES,
            });
        }
        if let Some(parent) = spec.path.parent() {
            if !parent.as_os_str().is_empty() && !parent.is_dir() {
                return Err(StorageError::InvalidPath {
                    path: spec.path.clone(),
                    reason: "parent directory does not exist".to_string(),
                });
            }
        }
        match spec.format {
            DiskFormat::Raw => create_raw(&spec.path, spec.size_bytes, overwrite)?,
            DiskFormat::Qcow2 => self.create_qcow2(&spec.path, spec.size_bytes, overwrite)?,
        }
        Ok(DiskInfo {
            path: spec.path.clone(),
            format: spec.format,
            virtual_size_bytes: spec.size_bytes,
        })
    }

    fn create_qcow2(
        &self,
        path: &Path,
        size_bytes: u64,
        overwrite: bool,
    ) -> Result<(), StorageError> {
        let qemu_img = self.qemu_img.as_ref().ok_or_else(|| {
            StorageError::QemuImgMissing(DiskFormat::Qcow2.qemu_name().to_string())
        })?;
        let (temporary, file) = create_temporary_file(path)?;
        drop(file);
        let output = Command::new(qemu_img)
            .arg("create")
            .arg("-f")
            .arg("qcow2")
            .arg(&temporary)
            .arg(format!("{size_bytes}"))
            .output();
        let output = match output {
            Ok(output) => output,
            Err(source) => {
                let _ = fs::remove_file(&temporary);
                return Err(StorageError::Io {
                    path: path.into(),
                    source,
                });
            }
        };
        if !output.status.success() {
            let _ = fs::remove_file(&temporary);
            return Err(StorageError::QemuImgFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        commit_temporary(&temporary, path, overwrite)
    }
}

fn create_temporary_file(path: &Path) -> Result<(PathBuf, File), StorageError> {
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "disk".to_string());
    for _ in 0..100 {
        let sequence = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{stem}.angius-{}-{sequence}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(StorageError::Io {
                    path: candidate,
                    source,
                })
            }
        }
    }
    Err(StorageError::Io {
        path: path.into(),
        source: io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve a temporary disk path",
        ),
    })
}

fn commit_temporary(temporary: &Path, path: &Path, overwrite: bool) -> Result<(), StorageError> {
    let result = if overwrite {
        fs::rename(temporary, path)
    } else {
        // Linking is atomic and refuses to replace an existing destination,
        // including one created after validation.
        fs::hard_link(temporary, path)
    };
    match result {
        Ok(()) => {
            if !overwrite {
                fs::remove_file(temporary).map_err(|source| StorageError::Io {
                    path: temporary.into(),
                    source,
                })?;
            }
            Ok(())
        }
        Err(source) => {
            let _ = fs::remove_file(temporary);
            if source.kind() == io::ErrorKind::AlreadyExists {
                Err(StorageError::AlreadyExists(path.into()))
            } else {
                Err(StorageError::Io {
                    path: path.into(),
                    source,
                })
            }
        }
    }
}

fn validate_disk_path(path: &Path, overwrite: bool) -> Result<(), StorageError> {
    if path.as_os_str().is_empty() {
        return Err(StorageError::InvalidPath {
            path: path.into(),
            reason: "must not be empty".to_string(),
        });
    }
    if path == Path::new("/") {
        return Err(StorageError::InvalidPath {
            path: path.into(),
            reason: "must not be the host root directory".to_string(),
        });
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(StorageError::InvalidPath {
                    path: path.into(),
                    reason: "symbolic links are not accepted as disk destinations".to_string(),
                });
            }
            if metadata.is_dir() {
                return Err(StorageError::InvalidPath {
                    path: path.into(),
                    reason: "is a directory".to_string(),
                });
            }
            if !metadata.is_file() {
                return Err(StorageError::InvalidPath {
                    path: path.into(),
                    reason: "must be a regular file, not a device or special file".to_string(),
                });
            }
            if !overwrite {
                return Err(StorageError::AlreadyExists(path.into()));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(StorageError::Io {
                path: path.into(),
                source,
            });
        }
    }
    Ok(())
}

fn create_raw(path: &Path, size_bytes: u64, overwrite: bool) -> Result<(), StorageError> {
    let (temporary, file) = create_temporary_file(path)?;
    let result = (|| {
        file.set_len(size_bytes)
            .map_err(|source| StorageError::Io {
                path: temporary.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| StorageError::Io {
            path: temporary.clone(),
            source,
        })
    })();
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    commit_temporary(&temporary, path, overwrite)
}

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() && is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_sparse_raw_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("guest.raw");
        let spec = DiskSpec {
            path: path.clone(),
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Raw,
        };
        let info = StorageManager::new(None).create_disk(&spec, false).unwrap();
        assert_eq!(info.path, path);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), MIN_DISK_BYTES);
    }

    #[test]
    fn creates_qcow2_when_qemu_img_is_available() {
        let manager = StorageManager::discover();
        if manager.qemu_img().is_none() {
            eprintln!("skipping qcow2 test: qemu-img is not installed");
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("guest.qcow2");
        let spec = DiskSpec {
            path: path.clone(),
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Qcow2,
        };
        let info = manager.create_disk(&spec, false).unwrap();
        assert_eq!(info.format, DiskFormat::Qcow2);
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
    }

    #[test]
    fn refuses_to_overwrite_without_explicit_permission() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("guest.raw");
        std::fs::write(&path, b"do not replace").unwrap();
        let spec = DiskSpec {
            path,
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Raw,
        };
        assert!(matches!(
            StorageManager::new(None).create_disk(&spec, false),
            Err(StorageError::AlreadyExists(_))
        ));
    }

    #[test]
    fn overwrite_replaces_the_destination_atomically() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("guest.raw");
        std::fs::write(&path, b"old").unwrap();
        let spec = DiskSpec {
            path: path.clone(),
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Raw,
        };
        StorageManager::new(None).create_disk(&spec, true).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), MIN_DISK_BYTES);
        let temporary: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".angius-"))
            .collect();
        assert!(
            temporary.is_empty(),
            "temporary disk files must be cleaned up"
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_executable_tools_are_not_discovered() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("qemu-img");
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!is_executable(&path));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(is_executable(&path));
    }

    #[test]
    fn rejects_a_character_device() {
        let spec = DiskSpec {
            path: "/dev/null".into(),
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Raw,
        };
        assert!(matches!(
            StorageManager::new(None).create_disk(&spec, true),
            Err(StorageError::InvalidPath { .. })
        ));
    }

    #[test]
    fn rejects_a_symlink_destination() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target.raw");
        let link = directory.path().join("link.raw");
        std::fs::write(&target, b"target").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let spec = DiskSpec {
            path: link,
            size_bytes: MIN_DISK_BYTES,
            format: DiskFormat::Raw,
        };
        assert!(matches!(
            StorageManager::new(None).create_disk(&spec, true),
            Err(StorageError::InvalidPath { .. })
        ));
    }
}
