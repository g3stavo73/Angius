// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

mod native;

use serde_json::Value;

use crate::error::AvanTError;

pub use native::NativeAvanTProvider;

pub const EXPECTED_ABI_VERSION: u32 = 1;

/// Measured host capabilities reported by AvanT.
#[derive(Debug, Clone, PartialEq)]
pub struct AvanTCapabilities {
    pub abi_version: u32,
    pub logical_cores: u32,
    pub affinity_cores: u32,
    pub effective_cores: f64,
    pub memory_total_bytes: u64,
    pub memory_available_bytes: u64,
    pub backend_count: u32,
    pub flags: u32,
    pub physical_gpu_count: u32,
    pub capabilities_json: String,
    pub devices_json: String,
}

impl AvanTCapabilities {
    pub fn has_cpu(&self) -> bool {
        self.flags & 1 != 0
    }

    pub fn has_software_gpu(&self) -> bool {
        self.flags & 2 != 0
    }

    pub fn has_physical_gpu(&self) -> bool {
        self.flags & 4 != 0
    }
}

/// AvanT's answer to an AHNR validation request.
#[derive(Debug, Clone, PartialEq)]
pub struct AhrValidation {
    pub valid: bool,
    pub report_json: String,
    pub errors: Vec<String>,
}

impl AhrValidation {
    pub fn from_json(report_json: String) -> Result<Self, AvanTError> {
        let value: Value = serde_json::from_str(&report_json)
            .map_err(|error| AvanTError::InvalidReport(error.to_string()))?;
        let valid = value
            .get("valid")
            .and_then(Value::as_bool)
            .ok_or_else(|| AvanTError::InvalidReport("missing boolean 'valid'".to_string()))?;
        let errors = value
            .get("errors")
            .and_then(Value::as_array)
            .map(|errors| {
                errors
                    .iter()
                    .filter_map(|error| {
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .or_else(|| error.as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            valid,
            report_json,
            errors,
        })
    }
}

/// A built AHNR machine. The handle is owned by the provider and released on drop.
pub trait AhrMachine {
    fn report_json(&self) -> Result<String, AvanTError>;
    fn capacity_json(&self) -> Result<String, AvanTError>;
}

/// AvanT's answer to an AHNR build request.
pub struct AhrBuild {
    pub accepted: bool,
    pub report_json: String,
    pub machine: Option<Box<dyn AhrMachine>>,
}

impl std::fmt::Debug for AhrBuild {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AhrBuild")
            .field("accepted", &self.accepted)
            .field("machine", &self.machine.is_some())
            .field("report_json", &self.report_json)
            .finish()
    }
}

impl AhrBuild {
    pub fn from_json(
        report_json: String,
        machine: Option<Box<dyn AhrMachine>>,
    ) -> Result<Self, AvanTError> {
        let value: Value = serde_json::from_str(&report_json)
            .map_err(|error| AvanTError::InvalidReport(error.to_string()))?;
        let accepted = value
            .get("accepted")
            .and_then(Value::as_bool)
            .ok_or_else(|| AvanTError::InvalidReport("missing boolean 'accepted'".to_string()))?;
        Ok(Self {
            accepted,
            report_json,
            machine,
        })
    }
}

/// The boundary between Angius and AvanT AHNR.
///
/// Implementations must not shell out to Python, the former AvanT CLI, or
/// parse command output. The native implementation calls the versioned C ABI.
pub trait AvanTProvider {
    fn abi_version(&self) -> Result<u32, AvanTError>;
    fn version_json(&self) -> Result<String, AvanTError>;
    fn capabilities(&self) -> Result<AvanTCapabilities, AvanTError>;
    fn validate_ahr(&self, document: &str) -> Result<AhrValidation, AvanTError>;
    fn build_ahr(&self, document: &str) -> Result<AhrBuild, AvanTError>;
}

/// Test and offline provider. It never pretends to be the native engine.
#[derive(Debug, Clone)]
pub struct MockAvanTProvider {
    pub abi_version: u32,
    pub reject_validation: bool,
    pub reject_build: bool,
    pub capabilities: AvanTCapabilities,
}

impl Default for MockAvanTProvider {
    fn default() -> Self {
        Self {
            abi_version: EXPECTED_ABI_VERSION,
            reject_validation: false,
            reject_build: false,
            capabilities: AvanTCapabilities {
                abi_version: EXPECTED_ABI_VERSION,
                logical_cores: 4,
                affinity_cores: 4,
                effective_cores: 4.0,
                memory_total_bytes: 8 * 1024 * 1024 * 1024,
                memory_available_bytes: 6 * 1024 * 1024 * 1024,
                backend_count: 1,
                flags: 3,
                physical_gpu_count: 0,
                capabilities_json: r#"{"schema":"avant.capabilities/v1","mock":true}"#.to_string(),
                devices_json: r#"{"schema":"avant.device/v1","mock":true}"#.to_string(),
            },
        }
    }
}

impl MockAvanTProvider {
    pub fn with_abi_version(mut self, version: u32) -> Self {
        self.abi_version = version;
        self
    }

    pub fn rejecting_validation(mut self) -> Self {
        self.reject_validation = true;
        self
    }

    pub fn rejecting_build(mut self) -> Self {
        self.reject_build = true;
        self
    }

    fn document_id(document: &str) -> Result<String, AvanTError> {
        let value: Value = serde_json::from_str(document)
            .map_err(|error| AvanTError::InvalidReport(error.to_string()))?;
        if value.get("schema").and_then(Value::as_str) != Some("avant.ahr/v1") {
            return Err(AvanTError::InvalidReport(
                "expected an avant.ahr/v1 document".to_string(),
            ));
        }
        value
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| AvanTError::InvalidReport("missing machine id".to_string()))
    }
}

impl AvanTProvider for MockAvanTProvider {
    fn abi_version(&self) -> Result<u32, AvanTError> {
        Ok(self.abi_version)
    }

    fn version_json(&self) -> Result<String, AvanTError> {
        Ok(format!(
            r#"{{"schema":"avant.version/v1","version":"mock","abi":{}}}"#,
            self.abi_version
        ))
    }

    fn capabilities(&self) -> Result<AvanTCapabilities, AvanTError> {
        Ok(self.capabilities.clone())
    }

    fn validate_ahr(&self, document: &str) -> Result<AhrValidation, AvanTError> {
        let id = Self::document_id(document)?;
        let valid = !self.reject_validation;
        let report = serde_json::json!({
            "schema": "avant.ahr-validation/v1",
            "machine_id": id,
            "valid": valid,
            "errors": if valid { Vec::<Value>::new() } else { vec![serde_json::json!({"code":"mock.rejected","message":"mock provider rejected the machine"})] },
            "warnings": [],
            "limitations": ["mock provider; not a native AvanT engine"]
        });
        AhrValidation::from_json(serde_json::to_string(&report).unwrap())
    }

    fn build_ahr(&self, document: &str) -> Result<AhrBuild, AvanTError> {
        let id = Self::document_id(document)?;
        let accepted = !self.reject_build;
        let report = serde_json::json!({
            "schema": "avant.ahr-build/v1",
            "machine_id": id,
            "accepted": accepted,
            "validation": {
                "schema": "avant.ahr-validation/v1",
                "valid": accepted,
                "errors": if accepted { Vec::<Value>::new() } else { vec![serde_json::json!({"code":"mock.rejected","message":"mock provider rejected the machine"})] }
            },
            "limitations": ["mock provider; not a native AvanT engine"]
        });
        let machine = accepted.then(|| {
            Box::new(MockAhrMachine {
                report_json: serde_json::to_string(&report).unwrap(),
                capacity_json: r#"{"schema":"avant.ahr-capacity/v1","mock":true}"#.to_string(),
            }) as Box<dyn AhrMachine>
        });
        AhrBuild::from_json(serde_json::to_string(&report).unwrap(), machine)
    }
}

#[derive(Debug)]
struct MockAhrMachine {
    report_json: String,
    capacity_json: String,
}

impl AhrMachine for MockAhrMachine {
    fn report_json(&self) -> Result<String, AvanTError> {
        Ok(self.report_json.clone())
    }

    fn capacity_json(&self) -> Result<String, AvanTError> {
        Ok(self.capacity_json.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_provider_returns_typed_reports() {
        let provider = MockAvanTProvider::default();
        assert_eq!(provider.abi_version().unwrap(), EXPECTED_ABI_VERSION);
        let document = r#"{"schema":"avant.ahr/v1","id":"ahr:test"}"#;
        let validation = provider.validate_ahr(document).unwrap();
        assert!(validation.valid);
        let build = provider.build_ahr(document).unwrap();
        assert!(build.accepted);
        assert!(build.machine.is_some());
        assert!(build
            .machine
            .unwrap()
            .capacity_json()
            .unwrap()
            .contains("mock"));
    }

    #[test]
    fn mock_provider_can_reject() {
        let provider = MockAvanTProvider::default().rejecting_validation();
        let validation = provider
            .validate_ahr(r#"{"schema":"avant.ahr/v1","id":"ahr:test"}"#)
            .unwrap();
        assert!(!validation.valid);
        assert!(!validation.errors.is_empty());
    }

    #[test]
    fn mock_provider_rejects_non_ahr_documents() {
        let provider = MockAvanTProvider::default();
        assert!(provider.validate_ahr("{}").is_err());
    }
}
