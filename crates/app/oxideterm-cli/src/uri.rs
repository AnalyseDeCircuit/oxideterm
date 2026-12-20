// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use clap::Args;
use oxideterm_ssh_launch::parse_connection_uri;
use zeroize::Zeroizing;

use crate::{
    error::{CliError, CliResult},
    ssh::{current_username, launch_request},
};

#[derive(Args)]
pub struct ConnectionUriArgs {
    #[arg(
        value_name = "URI",
        help = "Connection URI using ssh://, telnet://, mosh://, et://, rdp://, vnc://, or spice://"
    )]
    pub uri: String,
}

impl fmt::Debug for ConnectionUriArgs {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ConnectionUriArgs([redacted URI])")
    }
}

pub fn run(args: ConnectionUriArgs) -> CliResult<i32> {
    let uri = Zeroizing::new(args.uri);
    let launch = parse_connection_uri(&uri, current_username().as_deref())
        .map_err(|error| CliError::new("invalid_connection_uri", error.to_string(), false))?;
    launch_request(launch)?;
    println!("Opening temporary connection in OxideTerm");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_ssh_launch::{
        NativeConnectionLaunch, ParseConnectionUriError, TemporaryEtJumphost, TemporaryEtLaunch,
    };

    #[test]
    fn et_authority_and_query_keep_bootstrap_and_session_ports_distinct() {
        let default = parse_connection_uri("et://shell.test", Some("local")).unwrap();
        assert_eq!(
            default,
            NativeConnectionLaunch::Et(TemporaryEtLaunch {
                host: "shell.test".into(),
                username: "local".into(),
                et_port: 2022,
                ssh_port: 22,
                jumphost: None,
                password: None,
            })
        );
        let via_jump = parse_connection_uri(
            "ET://ops@[2001:db8::10]:2200?et_port=3200&jumphost=hop@[::1]&jport=3201",
            None,
        )
        .unwrap();
        assert_eq!(
            via_jump,
            NativeConnectionLaunch::Et(TemporaryEtLaunch {
                host: "2001:db8::10".into(),
                username: "ops".into(),
                et_port: 3200,
                ssh_port: 2200,
                jumphost: Some(TemporaryEtJumphost {
                    host: "::1".into(),
                    username: "hop".into(),
                    ssh_port: 22,
                    et_port: 3201
                }),
                password: None,
            })
        );
    }

    #[test]
    fn et_rejects_credentials_and_invalid_authority_or_query_data() {
        for (uri, expected) in [
            (
                "et://ops:password-fixture@shell.test",
                ParseConnectionUriError::InvalidUserInfo,
            ),
            (
                "et://ops@shell.test?jumphost=hop:password-fixture@jump.test",
                ParseConnectionUriError::InvalidUserInfo,
            ),
            ("et://ops@shell.test:0", ParseConnectionUriError::Invalid),
            (
                "et://ops@shell.test?ssh_port=65536",
                ParseConnectionUriError::Invalid,
            ),
            (
                "et://ops@shell.test?jport=3200",
                ParseConnectionUriError::Invalid,
            ),
            (
                "et://ops@shell.test?ssh_port=22&ssh_port=23",
                ParseConnectionUriError::UnsupportedComponents,
            ),
            (
                "et://ops@shell.test?token=password-fixture",
                ParseConnectionUriError::UnsupportedComponents,
            ),
        ] {
            let error = parse_connection_uri(uri, None).unwrap_err();
            assert_eq!(error, expected);
            assert!(!error.to_string().contains("password-fixture"));
        }
    }
}
