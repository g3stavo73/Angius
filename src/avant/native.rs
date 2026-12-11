// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use std::ffi::{c_char, CStr};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;

use libloading::Library;

use super::{
    AhrBuild, AhrMachine, AhrValidation, AvanTCapabilities, AvanTProvider, EXPECTED_ABI_VERSION,
};
use crate::error::{AvanTError, AvanTStatus};

const ERROR_MESSAGE_CAPACITY: usize = 512;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct AvantError {
    struct_size: u32,
    abi_version: u32,
    status: i32,
    message: [u8; ERROR_MESSAGE_CAPACITY],
}

impl AvantError {
    fn new() -> Self {
        Self {
            struct_size: std::mem::size_of::<Self>() as u32,
            abi_version: EXPECTED_ABI_VERSION,
            status: 0,
            message: [0; ERROR_MESSAGE_CAPACITY],
        }
    }

    fn message(&self) -> String {
        let end = self
            .message
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(ERROR_MESSAGE_CAPACITY);
        String::from_utf8_lossy(&self.message[..end]).into_owned()
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct AvantCapabilities {
    struct_size: u32,
    abi_version: u32,
    logical_cores: u32,
    affinity_cores: u32,
    effective_cores: f64,
    memory_total_bytes: u64,
    memory_available_bytes: u64,
    backend_count: u32,
    flags: u32,
    physical_gpu_count: u32,
}

impl AvantCapabilities {
    fn new() -> Self {
        Self {
            struct_size: std::mem::size_of::<Self>() as u32,
            abi_version: EXPECTED_ABI_VERSION,
            logical_cores: 0,
            affinity_cores: 0,
            effective_cores: 0.0,
            memory_total_bytes: 0,
            memory_available_bytes: 0,
            backend_count: 0,
            flags: 0,
            physical_gpu_count: 0,
        }
    }
}

#[repr(C)]
struct AvantEngine {
    _private: [u8; 0],
}

#[repr(C)]
struct AvantMachine {
    _private: [u8; 0],
}

type FnAbiVersion = unsafe extern "C" fn() -> u32;
type FnVersionString = unsafe extern "C" fn() -> *const c_char;
type FnVersionJson = unsafe extern "C" fn(*mut *mut c_char, *mut AvantError) -> i32;
type FnEngineCreate = unsafe extern "C" fn(*mut *mut AvantEngine, *mut AvantError) -> i32;
type FnEngineDestroy = unsafe extern "C" fn(*mut AvantEngine);
type FnEngineCapabilities =
    unsafe extern "C" fn(*mut AvantEngine, *mut AvantCapabilities, *mut AvantError) -> i32;
type FnEngineStringOut =
    unsafe extern "C" fn(*mut AvantEngine, *mut *mut c_char, *mut AvantError) -> i32;
type FnEngineValidate = unsafe extern "C" fn(
    *mut AvantEngine,
    *const c_char,
    usize,
    *mut *mut c_char,
    *mut AvantError,
) -> i32;
type FnEngineBuild = unsafe extern "C" fn(
    *mut AvantEngine,
    *const c_char,
    usize,
    *mut *mut AvantMachine,
    *mut *mut c_char,
    *mut AvantError,
) -> i32;
type FnMachineStringOut =
    unsafe extern "C" fn(*mut AvantMachine, *mut *mut c_char, *mut AvantError) -> i32;
type FnMachineDestroy = unsafe extern "C" fn(*mut AvantMachine);
type FnStringFree = unsafe extern "C" fn(*mut c_char);

struct NativeApi {
    _library: Library,
    path: PathBuf,
    abi_version: FnAbiVersion,
    version_string: FnVersionString,
    version_json: FnVersionJson,
    engine_create: FnEngineCreate,
    engine_destroy: FnEngineDestroy,
    engine_capabilities: FnEngineCapabilities,
    engine_capabilities_json: FnEngineStringOut,
    engine_devices_json: FnEngineStringOut,
    engine_validate_ahr: FnEngineValidate,
    engine_build_ahr: FnEngineBuild,
    machine_report_json: FnMachineStringOut,
    machine_capacity_json: FnMachineStringOut,
    machine_destroy: FnMachineDestroy,
    string_free: FnStringFree,
}

impl NativeApi {
    fn load(path: &Path) -> Result<Self, AvanTError> {
        let library = unsafe { Library::new(path) }
            .map_err(|error| AvanTError::Load(format!("{}: {error}", path.display())))?;
        unsafe {
            Ok(Self {
                abi_version: symbol(&library, b"avant_capi_abi_version\0")?,
                version_string: symbol(&library, b"avant_capi_version_string\0")?,
                version_json: symbol(&library, b"avant_version_json\0")?,
                engine_create: symbol(&library, b"avant_engine_create\0")?,
                engine_destroy: symbol(&library, b"avant_engine_destroy\0")?,
                engine_capabilities: symbol(&library, b"avant_engine_capabilities\0")?,
                engine_capabilities_json: symbol(&library, b"avant_engine_capabilities_json\0")?,
                engine_devices_json: symbol(&library, b"avant_engine_devices_json\0")?,
                engine_validate_ahr: symbol(&library, b"avant_engine_validate_ahr_json\0")?,
                engine_build_ahr: symbol(&library, b"avant_engine_build_ahr_json\0")?,
                machine_report_json: symbol(&library, b"avant_machine_report_json\0")?,
                machine_capacity_json: symbol(&library, b"avant_machine_capacity_json\0")?,
                machine_destroy: symbol(&library, b"avant_machine_destroy\0")?,
                string_free: symbol(&library, b"avant_string_free\0")?,
                path: path.to_path_buf(),
                _library: library,
            })
        }
    }

    fn abi_version(&self) -> u32 {
        unsafe { (self.abi_version)() }
    }

    fn version_string(&self) -> String {
        unsafe {
            let pointer = (self.version_string)();
            if pointer.is_null() {
                return String::new();
            }
            CStr::from_ptr(pointer).to_string_lossy().into_owned()
        }
    }

    fn take_string(&self, pointer: *mut c_char) -> String {
        if pointer.is_null() {
            return String::new();
        }
        let value = unsafe { CStr::from_ptr(pointer).to_string_lossy().into_owned() };
        unsafe { (self.string_free)(pointer) };
        value
    }

    fn error_from(&self, error: &AvantError) -> AvanTError {
        AvanTError::NativeStatus {
            status: AvanTStatus::from_i32(error.status),
            message: error.message(),
        }
    }

    fn status_result(&self, status: i32, error: &AvantError) -> Result<(), AvanTError> {
        if status == 0 {
            Ok(())
        } else {
            Err(self.error_from(error))
        }
    }
}

unsafe fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, AvanTError> {
    library
        .get::<T>(name)
        .map(|symbol| *symbol)
        .map_err(|error| {
            AvanTError::Load(format!(
                "missing C ABI symbol '{}': {error}",
                String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
            ))
        })
}

/// Native AvanT provider backed by the versioned C ABI.
pub struct NativeAvanTProvider {
    api: Arc<NativeApi>,
    engine: *mut AvantEngine,
    _not_send: std::marker::PhantomData<*mut ()>,
}

impl std::fmt::Debug for NativeAvanTProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativeAvanTProvider")
            .field("path", &self.api.path)
            .field("abi_version", &self.api.abi_version())
            .field("version", &self.api.version_string())
            .finish()
    }
}

impl NativeAvanTProvider {
    /// Loads `libavant` from an explicit path or from the documented search path.
    pub fn load(explicit: Option<&Path>) -> Result<Self, AvanTError> {
        let candidates = if let Some(path) = explicit {
            vec![path.to_path_buf()]
        } else {
            default_library_candidates()
        };
        let mut failures = Vec::new();
        let mut saw_existing_candidate = false;
        for path in &candidates {
            if path.exists() {
                saw_existing_candidate = true;
            }
            let api = match NativeApi::load(path) {
                Ok(api) => api,
                Err(error) => {
                    failures.push(format!("{}: {error}", path.display()));
                    continue;
                }
            };
            let found = api.abi_version();
            if found != EXPECTED_ABI_VERSION {
                return Err(AvanTError::AbiMismatch {
                    expected: EXPECTED_ABI_VERSION,
                    found,
                });
            }
            let mut error = AvantError::new();
            let mut engine = ptr::null_mut();
            let status = unsafe { (api.engine_create)(&mut engine, &mut error) };
            if status != 0 {
                return Err(api.error_from(&error));
            }
            if engine.is_null() {
                return Err(AvanTError::Unavailable(
                    "AvanT returned a null engine handle".to_string(),
                ));
            }
            return Ok(Self {
                api: Arc::new(api),
                engine,
                _not_send: std::marker::PhantomData,
            });
        }
        if saw_existing_candidate {
            Err(AvanTError::Load(failures.join("; ")))
        } else {
            Err(AvanTError::LibraryNotFound(candidates))
        }
    }

    pub fn library_path(&self) -> &Path {
        &self.api.path
    }

    pub fn version_string(&self) -> String {
        self.api.version_string()
    }

    fn engine(&self) -> *mut AvantEngine {
        self.engine
    }
}

impl Drop for NativeAvanTProvider {
    fn drop(&mut self) {
        if !self.engine.is_null() {
            unsafe { (self.api.engine_destroy)(self.engine) };
            self.engine = ptr::null_mut();
        }
    }
}

impl AvanTProvider for NativeAvanTProvider {
    fn abi_version(&self) -> Result<u32, AvanTError> {
        Ok(self.api.abi_version())
    }

    fn version_json(&self) -> Result<String, AvanTError> {
        let mut error = AvantError::new();
        let mut output = ptr::null_mut();
        let status = unsafe { (self.api.version_json)(&mut output, &mut error) };
        self.api.status_result(status, &error)?;
        if output.is_null() {
            return Err(AvanTError::MissingReport);
        }
        Ok(self.api.take_string(output))
    }

    fn capabilities(&self) -> Result<AvanTCapabilities, AvanTError> {
        let mut error = AvantError::new();
        let mut raw = AvantCapabilities::new();
        let status = unsafe { (self.api.engine_capabilities)(self.engine(), &mut raw, &mut error) };
        self.api.status_result(status, &error)?;

        let mut json_error = AvantError::new();
        let mut json_pointer = ptr::null_mut();
        let json_status = unsafe {
            (self.api.engine_capabilities_json)(self.engine(), &mut json_pointer, &mut json_error)
        };
        self.api.status_result(json_status, &json_error)?;
        if json_pointer.is_null() {
            return Err(AvanTError::MissingReport);
        }
        let capabilities_json = self.api.take_string(json_pointer);

        let mut devices_error = AvantError::new();
        let mut devices_pointer = ptr::null_mut();
        let devices_status = unsafe {
            (self.api.engine_devices_json)(self.engine(), &mut devices_pointer, &mut devices_error)
        };
        self.api.status_result(devices_status, &devices_error)?;
        if devices_pointer.is_null() {
            return Err(AvanTError::MissingReport);
        }
        let devices_json = self.api.take_string(devices_pointer);

        Ok(AvanTCapabilities {
            abi_version: raw.abi_version,
            logical_cores: raw.logical_cores,
            affinity_cores: raw.affinity_cores,
            effective_cores: raw.effective_cores,
            memory_total_bytes: raw.memory_total_bytes,
            memory_available_bytes: raw.memory_available_bytes,
            backend_count: raw.backend_count,
            flags: raw.flags,
            physical_gpu_count: raw.physical_gpu_count,
            capabilities_json,
            devices_json,
        })
    }

    fn validate_ahr(&self, document: &str) -> Result<AhrValidation, AvanTError> {
        let mut error = AvantError::new();
        let mut output = ptr::null_mut();
        let status = unsafe {
            (self.api.engine_validate_ahr)(
                self.engine(),
                document.as_ptr().cast(),
                document.len(),
                &mut output,
                &mut error,
            )
        };
        self.api.status_result(status, &error)?;
        if output.is_null() {
            return Err(AvanTError::MissingReport);
        }
        AhrValidation::from_json(self.api.take_string(output))
    }

    fn build_ahr(&self, document: &str) -> Result<AhrBuild, AvanTError> {
        let mut error = AvantError::new();
        let mut machine = ptr::null_mut();
        let mut output = ptr::null_mut();
        let status = unsafe {
            (self.api.engine_build_ahr)(
                self.engine(),
                document.as_ptr().cast(),
                document.len(),
                &mut machine,
                &mut output,
                &mut error,
            )
        };
        let report = if output.is_null() {
            None
        } else {
            Some(self.api.take_string(output))
        };
        if status != 0 {
            if !machine.is_null() {
                unsafe { (self.api.machine_destroy)(machine) };
            }
            if let Some(report) = report {
                let build = AhrBuild::from_json(report, None)?;
                if !build.accepted {
                    return Ok(build);
                }
            }
            return Err(self.api.error_from(&error));
        }
        let Some(report) = report else {
            if !machine.is_null() {
                unsafe { (self.api.machine_destroy)(machine) };
            }
            return Err(AvanTError::MissingReport);
        };
        let machine = if machine.is_null() {
            None
        } else {
            Some(Box::new(NativeAhrMachine {
                api: Arc::clone(&self.api),
                machine,
                _not_send: std::marker::PhantomData,
            }) as Box<dyn AhrMachine>)
        };
        let build = AhrBuild::from_json(report, machine)?;
        if build.accepted && build.machine.is_none() {
            return Err(AvanTError::Unavailable(
                "AvanT accepted the AHNR build but returned no machine handle".to_string(),
            ));
        }
        Ok(build)
    }
}

struct NativeAhrMachine {
    api: Arc<NativeApi>,
    machine: *mut AvantMachine,
    _not_send: std::marker::PhantomData<*mut ()>,
}

impl Drop for NativeAhrMachine {
    fn drop(&mut self) {
        if !self.machine.is_null() {
            unsafe { (self.api.machine_destroy)(self.machine) };
            self.machine = ptr::null_mut();
        }
    }
}

impl AhrMachine for NativeAhrMachine {
    fn report_json(&self) -> Result<String, AvanTError> {
        let mut error = AvantError::new();
        let mut output = ptr::null_mut();
        let status =
            unsafe { (self.api.machine_report_json)(self.machine, &mut output, &mut error) };
        self.api.status_result(status, &error)?;
        if output.is_null() {
            return Err(AvanTError::MissingReport);
        }
        Ok(self.api.take_string(output))
    }

    fn capacity_json(&self) -> Result<String, AvanTError> {
        let mut error = AvantError::new();
        let mut output = ptr::null_mut();
        let status =
            unsafe { (self.api.machine_capacity_json)(self.machine, &mut output, &mut error) };
        self.api.status_result(status, &error)?;
        if output.is_null() {
            return Err(AvanTError::MissingReport);
        }
        Ok(self.api.take_string(output))
    }
}

/// Candidate library paths for Linux and other Unix hosts.
pub fn default_library_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("AVANT_LIBRARY_PATH") {
        candidates.push(PathBuf::from(path));
    }
    if let Some(directory) = std::env::var_os("AVANT_CAPI_LIB_DIR") {
        let directory = PathBuf::from(directory);
        for name in library_names() {
            candidates.push(directory.join(name));
        }
    }
    if let Ok(current) = std::env::current_dir() {
        for name in library_names() {
            candidates.push(current.join(name));
            candidates.push(current.join("build/dev").join(name));
            candidates.push(current.join("build/release").join(name));
        }
    }
    for variable in ["LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "PATH"] {
        if let Some(value) = std::env::var_os(variable) {
            for directory in std::env::split_paths(&value) {
                for name in library_names() {
                    candidates.push(directory.join(name));
                }
            }
        }
    }
    candidates.dedup();
    candidates
}

fn library_names() -> Vec<&'static str> {
    if cfg!(target_os = "windows") {
        vec!["avant.dll"]
    } else if cfg!(target_os = "macos") {
        vec!["libavant.dylib"]
    } else {
        vec!["libavant.so"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_message_is_bounded_and_utf8_lossy() {
        let mut error = AvantError::new();
        error.message[0] = b'o';
        error.message[1] = b'k';
        assert_eq!(error.message(), "ok");
    }

    #[test]
    fn candidate_list_is_non_empty() {
        assert!(!default_library_candidates().is_empty());
    }
}
