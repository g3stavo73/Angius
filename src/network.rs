// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Neko AI

use crate::config::{NetworkConfig, PortProtocol};
use crate::error::ConfigError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkPlan {
    /// True when the guest has no network device at all.
    pub isolated: bool,
    /// QEMU `-netdev` value. Management is never exposed through this value.
    pub netdev: Option<String>,
    /// QEMU device model paired with `netdev`.
    pub device: Option<&'static str>,
}

/// Translates the safe network configuration into a backend plan.
///
/// The default is isolation. User networking is the only implemented mode and
/// host forwards must bind to loopback. Tap networking needs host privileges
/// and is rejected rather than attempted silently.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetworkManager;

impl NetworkManager {
    pub fn validate(config: &NetworkConfig) -> Result<(), ConfigError> {
        Self::plan(config).map(|_| ())
    }

    pub fn plan(config: &NetworkConfig) -> Result<NetworkPlan, ConfigError> {
        match config {
            NetworkConfig::Disabled => Ok(NetworkPlan {
                isolated: true,
                netdev: None,
                device: None,
            }),
            NetworkConfig::User { host_forwards } => {
                let mut netdev = "user,id=net0".to_string();
                let mut seen = std::collections::HashSet::new();
                for forward in host_forwards {
                    if forward.host_port == 0 || forward.guest_port == 0 {
                        return Err(ConfigError::InvalidField {
                            field: "network.host_forwards",
                            reason: "ports must be greater than zero".to_string(),
                        });
                    }
                    if forward.host_address != "127.0.0.1" {
                        return Err(ConfigError::InvalidField {
                            field: "network.host_forwards.host_address",
                            reason: "host forwards must bind to 127.0.0.1; IPv6 forwarding is not implemented".to_string(),
                        });
                    }
                    let protocol = match forward.protocol {
                        PortProtocol::Tcp => "tcp",
                        PortProtocol::Udp => "udp",
                    };
                    if !seen.insert((protocol, forward.host_port)) {
                        return Err(ConfigError::InvalidField {
                            field: "network.host_forwards",
                            reason: format!("duplicate {protocol} host port {}", forward.host_port),
                        });
                    }
                    netdev.push_str(&format!(
                        ",hostfwd={protocol}:{}:{}-:{}",
                        forward.host_address, forward.host_port, forward.guest_port
                    ));
                }
                Ok(NetworkPlan {
                    isolated: false,
                    netdev: Some(netdev),
                    device: Some("virtio-net-pci,netdev=net0"),
                })
            }
            NetworkConfig::Tap { interface } => {
                if interface.trim().is_empty() {
                    return Err(ConfigError::InvalidField {
                        field: "network.interface",
                        reason: "must not be empty".to_string(),
                    });
                }
                Err(ConfigError::Unsupported(
                    "tap networking requires host privileges and is not implemented".to_string(),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PortForward;

    #[test]
    fn default_is_isolated() {
        let plan = NetworkManager::plan(&NetworkConfig::disabled()).unwrap();
        assert!(plan.isolated);
        assert!(plan.netdev.is_none());
    }

    #[test]
    fn loopback_forward_is_allowed() {
        let plan = NetworkManager::plan(&NetworkConfig::User {
            host_forwards: vec![PortForward {
                host_address: "127.0.0.1".to_string(),
                host_port: 2222,
                guest_port: 22,
                protocol: PortProtocol::Tcp,
            }],
        })
        .unwrap();
        assert!(!plan.isolated);
        assert!(plan.netdev.unwrap().contains("127.0.0.1:2222-:22"));
    }

    #[test]
    fn duplicate_host_port_is_rejected() {
        let forward = PortForward {
            host_address: "127.0.0.1".to_string(),
            host_port: 2222,
            guest_port: 22,
            protocol: PortProtocol::Tcp,
        };
        assert!(matches!(
            NetworkManager::plan(&NetworkConfig::User {
                host_forwards: vec![forward.clone(), forward],
            }),
            Err(ConfigError::InvalidField { .. })
        ));
    }

    #[test]
    fn public_forward_is_rejected() {
        assert!(matches!(
            NetworkManager::plan(&NetworkConfig::User {
                host_forwards: vec![PortForward {
                    host_address: "0.0.0.0".to_string(),
                    host_port: 2222,
                    guest_port: 22,
                    protocol: PortProtocol::Tcp,
                }],
            }),
            Err(ConfigError::InvalidField { .. })
        ));
    }

    #[test]
    fn tap_is_explicitly_unsupported() {
        assert!(matches!(
            NetworkManager::plan(&NetworkConfig::Tap {
                interface: "tap0".to_string()
            }),
            Err(ConfigError::Unsupported(_))
        ));
    }
}
