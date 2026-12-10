// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;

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
        if path.exists() && overwrite {
            fs::remove_file(path).map_err(|source| StorageError::Io {
                path: path.into(),
                source,
            })?;
        }
        let output = Command::new(qemu_img)
            .arg("create")
            .arg("-f")
            .arg("qcow2")
            .arg(path)
            .arg(format!("{size_bytes}"))
            .output()
            .map_err(|source| StorageError::Io {
                path: path.into(),
                source,
            })?;
        if !output.status.success() {
            return Err(StorageError::QemuImgFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        Ok(())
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
    let mut options = OpenOptions::new();
    options.write(true).create(true);
    if overwrite {
        options.truncate(true);
    } else {
        options.create_new(true);
    }
    let file: File = options.open(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::AlreadyExists {
            StorageError::AlreadyExists(path.into())
        } else {
            StorageError::Io {
                path: path.into(),
                source,
            }
        }
    })?;
    file.set_len(size_bytes)
        .map_err(|source| StorageError::Io {
            path: path.into(),
            source,
        })?;
    file.sync_all().map_err(|source| StorageError::Io {
        path: path.into(),
        source,
    })?;
    Ok(())
}

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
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
