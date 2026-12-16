// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::io;

use oxideterm_backend_classification::{BackendErrorClass, classify_io_error_kind};

const BIND_DENIED: &str = "Permission denied binding to ";
const LOW_PORT_HINT: &str = " Ports below 1024 may require elevated privileges.";

fn may_require_elevation(port: u16) -> bool {
    // Port zero asks the OS to choose a port; it is not a privileged port.
    (1..1024).contains(&port)
}

#[derive(Debug, thiserror::Error)]
pub enum ForwardingError {
    #[error("forward rule not found: {0}")]
    NotFound(String),
    #[error("forward rule already exists: {0}")]
    AlreadyExists(String),
    #[error("forward rule is active and cannot be edited: {0}")]
    ActiveRuleCannotBeEdited(String),
    #[error("forward type is not implemented in native yet: {0}")]
    UnsupportedForwardType(&'static str),
    #[error("invalid forward rule: {0}")]
    InvalidRule(String),
    #[error("Connection failed: {0}")]
    ConnectionFailed(String),
    #[error("SSH forwarding failed: {0}")]
    Ssh(String),
    #[error("I/O forwarding failed: {0}")]
    Io(#[from] std::io::Error),
}

impl From<oxideterm_ssh::SshTransportError> for ForwardingError {
    fn from(error: oxideterm_ssh::SshTransportError) -> Self {
        match error {
            oxideterm_ssh::SshTransportError::ConnectionFailed(message) => {
                Self::ConnectionFailed(message)
            }
            other => Self::Ssh(other.to_string()),
        }
    }
}

pub(crate) fn tauri_local_bind_error(
    bind_address: &str,
    bind_port: u16,
    error: io::Error,
) -> ForwardingError {
    tauri_bind_error("local", bind_address, bind_port, error)
}

pub(crate) fn tauri_dynamic_bind_error(
    bind_address: &str,
    bind_port: u16,
    error: io::Error,
) -> ForwardingError {
    tauri_bind_error("dynamic", bind_address, bind_port, error)
}

fn tauri_bind_error(
    forward_kind: &str,
    bind_address: &str,
    bind_port: u16,
    error: io::Error,
) -> ForwardingError {
    // Keep the ConnectionFailed class used by the native forwarding API.
    let local_addr = format!("{bind_address}:{bind_port}");
    let message = match classify_io_error_kind(error.kind()) {
        Some(BackendErrorClass::PortInUse) => {
            format!(
                "Port already in use: {local_addr}. Another application may be using this port."
            )
        }
        Some(BackendErrorClass::PermissionDenied) => {
            let hint = if may_require_elevation(bind_port) {
                LOW_PORT_HINT
            } else {
                ""
            };
            format!("{BIND_DENIED}{local_addr}.{hint}")
        }
        _ if error.kind() == io::ErrorKind::AddrNotAvailable => {
            format!(
                "Address not available: {local_addr}. The specified address is not valid on this system."
            )
        }
        _ if forward_kind == "dynamic" => {
            format!("Failed to bind SOCKS5 proxy to {local_addr}: {error}")
        }
        _ => format!("Failed to bind to {local_addr}: {error}"),
    };
    ForwardingError::ConnectionFailed(message)
}

impl ForwardingError {
    /// The forwarding host delivers display strings. Recognize only this
    /// backend's exact diagnostic so unrelated failures keep their details.
    pub fn bind_permission_details(display: &str) -> Option<(&str, bool)> {
        let message = display
            .strip_prefix("Connection failed: ")?
            .strip_prefix(BIND_DENIED)?;
        let (endpoint, low_port) = match message.strip_suffix(LOW_PORT_HINT) {
            Some(endpoint) => (endpoint, true),
            None => (message, false),
        };
        let endpoint = endpoint.strip_suffix('.')?;
        let (_, port) = endpoint.rsplit_once(':')?;
        (low_port == may_require_elevation(port.parse().ok()?)).then_some((endpoint, low_port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denied_on_bind_hints_only_for_explicit_low_ports() {
        for (port, low) in [
            (0, false),
            (80, true),
            (1023, true),
            (1024, false),
            (3307, false),
        ] {
            let address = format!("localhost:{port}");
            let hint = if low {
                " Ports below 1024 may require elevated privileges."
            } else {
                ""
            };
            for bind_error in [tauri_local_bind_error, tauri_dynamic_bind_error] {
                let error = bind_error("localhost", port, io::ErrorKind::PermissionDenied.into());
                let message = error.to_string();
                assert!(matches!(error, ForwardingError::ConnectionFailed(_)));
                assert_eq!(
                    message,
                    format!("Connection failed: Permission denied binding to {address}.{hint}")
                );
                assert_eq!(
                    ForwardingError::bind_permission_details(&message),
                    Some((address.as_str(), low))
                );
            }
        }
    }
}
