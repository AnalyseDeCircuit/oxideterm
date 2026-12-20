// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::{fmt, net::Ipv6Addr, str::FromStr};

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum EtTunnelEndpoint {
    Tcp { host: String, port: u16 },
    Unix { path: String },
}

/// Source and destination are relative to the listener, not to the client.
/// Local and reverse rules are kept in separate lists on the pipe.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EtTunnelSpec {
    /// Absent when the peer allocates a Unix listener and exports its path.
    pub source: Option<EtTunnelEndpoint>,
    pub destination: EtTunnelEndpoint,
    pub environment_variable: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("Invalid ET tunnel rule")]
pub struct EtTunnelError;

pub(crate) fn valid_host(host: &str) -> bool {
    if host.contains(':') {
        let address = host.split_once('%').map_or(host, |(address, _)| address);
        address.parse::<Ipv6Addr>().is_ok()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":%._-".contains(&b))
    } else {
        !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }
}

impl EtTunnelEndpoint {
    pub fn validate(&self) -> Result<(), EtTunnelError> {
        match self {
            Self::Tcp { host, port } if *port != 0 && valid_host(host) => Ok(()),
            Self::Unix { path } if path.starts_with('/') && !path.chars().any(char::is_control) => {
                Ok(())
            }
            _ => Err(EtTunnelError),
        }
    }
}

impl FromStr for EtTunnelEndpoint {
    type Err = EtTunnelError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let value = if input.starts_with('/') {
            Self::Unix { path: input.into() }
        } else {
            let (host, port) = input.rsplit_once(':').unwrap_or(("localhost", input));
            let host = host
                .strip_prefix('[')
                .and_then(|h| h.strip_suffix(']'))
                .unwrap_or(host);
            Self::Tcp {
                host: host.into(),
                port: port.parse().map_err(|_| EtTunnelError)?,
            }
        };
        value.validate()?;
        Ok(value)
    }
}

impl fmt::Display for EtTunnelEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.validate().is_err() {
            return f.write_str("<invalid endpoint>");
        }
        match self {
            Self::Tcp { host, port } if host.contains(':') => write!(f, "[{host}]:{port}"),
            Self::Tcp { host, port } => write!(f, "{host}:{port}"),
            Self::Unix { path } => f.write_str(path),
        }
    }
}

impl EtTunnelSpec {
    pub fn validate(&self, reverse: bool) -> Result<(), EtTunnelError> {
        self.destination.validate()?;
        match (&self.source, &self.environment_variable) {
            (Some(source), None) => source.validate(),
            (None, Some(name))
                if reverse
                    && matches!(self.destination, EtTunnelEndpoint::Unix { .. })
                    && name
                        .as_bytes()
                        .first()
                        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                Ok(())
            }
            _ => Err(EtTunnelError),
        }
    }
}

impl FromStr for EtTunnelSpec {
    type Err = EtTunnelError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let fixed = |source: &str, destination: &str| -> Result<Self, EtTunnelError> {
            Ok(Self {
                source: Some(source.parse()?),
                destination: destination.parse()?,
                environment_variable: None,
            })
        };
        // The arrow form also represents Unix paths containing colons.
        let rule = if let Some((source, destination)) = input.split_once(" -> ") {
            fixed(source, destination)?
        } else if let Some((name, path)) = input.split_once(":/") {
            Self {
                source: None,
                destination: format!("/{path}").parse()?,
                environment_variable: Some(name.into()),
            }
        } else {
            let mut bracketed = false;
            let fields: Vec<_> = input
                .split(|c| match c {
                    '[' => {
                        bracketed = true;
                        false
                    }
                    ']' => {
                        bracketed = false;
                        false
                    }
                    ':' => !bracketed,
                    _ => false,
                })
                .collect();
            match fields.as_slice() {
                [source, destination] => fixed(source, destination)?,
                [source, host, port] => fixed(source, &format!("{host}:{port}"))?,
                [bind, source, host, port] => {
                    fixed(&format!("{bind}:{source}"), &format!("{host}:{port}"))?
                }
                _ => return Err(EtTunnelError),
            }
        };
        rule.validate(true)?;
        Ok(rule)
    }
}

impl fmt::Display for EtTunnelSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.validate(true).is_err() {
            return f.write_str("<invalid tunnel rule>");
        }
        match &self.source {
            Some(source) => write!(f, "{source} -> {}", self.destination),
            None => write!(
                f,
                "{}:{}",
                self.environment_variable.as_deref().unwrap_or_default(),
                self.destination
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_rules_preserve_ipv6_and_validate_generated_unix_sources() {
        let fixed: EtTunnelSpec = "[::1]:2200:localhost:22".parse().unwrap();
        assert_eq!(fixed.to_string(), "[::1]:2200 -> localhost:22");
        let generated: EtTunnelSpec = "APP_SOCKET:/tmp/app.sock".parse().unwrap();
        assert_eq!(
            generated,
            EtTunnelSpec {
                source: None,
                destination: EtTunnelEndpoint::Unix {
                    path: "/tmp/app.sock".into()
                },
                environment_variable: Some("APP_SOCKET".into()),
            }
        );
        assert_eq!(generated.validate(false), Err(EtTunnelError));
        assert_eq!(
            "APP_SOCKET:/tmp/a\n".parse::<EtTunnelSpec>(),
            Err(EtTunnelError)
        );
        assert_eq!(
            "localhost:0".parse::<EtTunnelEndpoint>(),
            Err(EtTunnelError)
        );
    }
}
