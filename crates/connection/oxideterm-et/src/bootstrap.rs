// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{EtIpFamily, EtSessionCredentials, tunnels::valid_host};
use oxideterm_ssh::{
    ConnectionConsumer, ManagedKeyResolver, SshConfig, SshConnectionRegistry, SshPromptHandler,
    SshSecretCommandOutput, SshTransportClient, SshTransportError,
};
use rand::{Rng, distributions::Alphanumeric};
use std::{sync::Arc, time::Duration};
use zeroize::Zeroizing;

pub const DEFAULT_ET_PORT: u16 = 2022;
pub const DEFAULT_ETTERMINAL_EXECUTABLE: &str = "etterminal";
const MAX_BOOTSTRAP_OUTPUT: usize = 64 * 1024;
const CREDENTIAL_MARKER: &[u8] = b"IDPASSKEY:";

pub struct EtJumphostBootstrapConfig {
    pub host: String,
    pub et_port: u16,
    pub ssh: SshConfig,
    pub server_executable: String,
    pub server_fifo: Option<String>,
}

pub struct EtBootstrapConfig {
    pub session_id: String,
    pub ssh: SshConfig,
    pub et_port: u16,
    pub et_host_override: Option<String>,
    pub server_executable: String,
    pub server_fifo: Option<String>,
    pub ip_family: EtIpFamily,
    pub term: String,
    pub timeout: Duration,
    pub jumphost: Option<EtJumphostBootstrapConfig>,
}

impl EtBootstrapConfig {
    pub fn new(session_id: impl Into<String>, ssh: SshConfig) -> Self {
        Self {
            session_id: session_id.into(),
            ssh,
            et_port: DEFAULT_ET_PORT,
            et_host_override: None,
            server_executable: DEFAULT_ETTERMINAL_EXECUTABLE.into(),
            server_fifo: None,
            ip_family: EtIpFamily::Auto,
            term: "xterm-256color".into(),
            timeout: Duration::from_secs(30),
            jumphost: None,
        }
    }
}

pub struct EtBootstrapContext {
    pub registry: SshConnectionRegistry,
    pub prompt_handler: Option<Arc<dyn SshPromptHandler>>,
    pub managed_key_resolver: Option<ManagedKeyResolver>,
}

#[derive(Debug)]
pub struct EtBootstrapResult {
    pub remote_host: String,
    pub remote_port: u16,
    pub ip_family: EtIpFamily,
    pub credentials: EtSessionCredentials,
    pub jumphost: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum EtBootstrapError {
    #[error("Invalid ET bootstrap configuration")]
    InvalidConfig,
    #[error("ET bootstrap SSH connection failed: {0}")]
    Ssh(String),
    #[error("ET bootstrap timed out")]
    TimedOut,
    #[error("ET bootstrap output exceeded the safety limit")]
    OutputTruncated,
    #[error("The remote etterminal executable was not found")]
    ExecutableNotFound,
    #[error("etterminal failed to register with etserver")]
    ServerFailed,
    #[error("etterminal did not return one valid IDPASSKEY response")]
    InvalidResponse,
}

pub async fn bootstrap_et(
    config: EtBootstrapConfig,
    context: EtBootstrapContext,
) -> Result<EtBootstrapResult, EtBootstrapError> {
    let target = config
        .et_host_override
        .unwrap_or_else(|| config.ssh.host.clone());
    if config.session_id.is_empty()
        || config.et_port == 0
        || !valid_host(&target)
        || config.timeout.is_zero()
        || config.term.is_empty()
        || config.term.len() > 128
        || !config
            .term
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
    {
        return Err(EtBootstrapError::InvalidConfig);
    }
    let target_command = command(
        &config.server_executable,
        config.server_fifo.as_deref(),
        None,
    )?;
    let jump = config
        .jumphost
        .map(|jump| {
            if jump.et_port == 0 || !valid_host(&jump.host) {
                return Err(EtBootstrapError::InvalidConfig);
            }
            let command = command(
                &jump.server_executable,
                jump.server_fifo.as_deref(),
                Some((&target, config.et_port)),
            )?;
            Ok((jump, command))
        })
        .transpose()?;

    // XXX requests server-generated credentials on peers that support rotation.
    let offered = EtSessionCredentials::new(random_alnum("XXX", 16), random_alnum("", 32))
        .map_err(|_| EtBootstrapError::InvalidConfig)?;
    let consumer = ConnectionConsumer::EtBootstrap(config.session_id);
    let output = run(
        &context,
        consumer.clone(),
        config.ssh,
        &target_command,
        bootstrap_stdin(&offered, &config.term),
        config.timeout,
    )
    .await?;
    drop(offered);
    let mut credentials = response(&output)?.ok_or(EtBootstrapError::InvalidResponse)?;
    drop(output);
    let jumphost = jump.is_some();
    let (remote_host, remote_port) = if let Some((mut jump, command)) = jump {
        jump.ssh.proxy_chain = None;
        let output = run(
            &context,
            consumer,
            jump.ssh,
            &command,
            bootstrap_stdin(&credentials, &config.term),
            config.timeout,
        )
        .await?;
        if let Some(confirmed) = response(&output)? {
            credentials = confirmed;
        } else if output.exit_code != Some(0) {
            return Err(EtBootstrapError::InvalidResponse);
        }
        (jump.host, jump.et_port)
    } else {
        (target, config.et_port)
    };
    Ok(EtBootstrapResult {
        remote_host,
        remote_port,
        ip_family: config.ip_family,
        credentials,
        jumphost,
    })
}

fn random_alnum(prefix: &str, length: usize) -> Zeroizing<String> {
    let mut value = Zeroizing::new(String::with_capacity(length));
    value.push_str(prefix);
    value.extend(
        rand::rngs::OsRng
            .sample_iter(Alphanumeric)
            .take(length - prefix.len())
            .map(char::from),
    );
    value
}

fn bootstrap_stdin(credentials: &EtSessionCredentials, term: &str) -> Zeroizing<Vec<u8>> {
    let mut input = Zeroizing::new(Vec::with_capacity(51 + term.len()));
    input.extend_from_slice(credentials.client_id().as_bytes());
    input.push(b'/');
    input.extend_from_slice(credentials.passkey().as_bytes());
    input.push(b'_');
    input.extend_from_slice(term.as_bytes());
    input.push(b'\n');
    input
}

fn command(
    executable: &str,
    fifo: Option<&str>,
    jump: Option<(&str, u16)>,
) -> Result<String, EtBootstrapError> {
    let valid_arg = |arg: &str| !arg.trim().is_empty() && !arg.chars().any(char::is_control);
    if !valid_arg(executable)
        || executable.starts_with('-')
        || fifo.is_some_and(|arg| !valid_arg(arg))
    {
        return Err(EtBootstrapError::InvalidConfig);
    }
    let quote = |arg: &str| format!("'{}'", arg.replace('\'', "'\\''"));
    let mut command = format!("{} --verbose=0", quote(executable));
    if let Some(fifo) = fifo {
        command.push_str(&format!(" --serverfifo={}", quote(fifo)));
    }
    if let Some((host, port)) = jump {
        command.push_str(&format!(
            " --jump --dsthost={} --dstport={}",
            quote(host),
            quote(&port.to_string())
        ));
    }
    Ok(command)
}

fn response(
    output: &SshSecretCommandOutput,
) -> Result<Option<EtSessionCredentials>, EtBootstrapError> {
    if output.truncated {
        return Err(EtBootstrapError::OutputTruncated);
    }
    match output.exit_code {
        Some(127) => return Err(EtBootstrapError::ExecutableNotFound),
        Some(code) if code != 0 => return Err(EtBootstrapError::ServerFailed),
        _ => {}
    }
    let mut credentials = None;
    for line in [&output.stdout, &output.stderr]
        .into_iter()
        .flat_map(|buffer| buffer.split(|b| *b == b'\n'))
    {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(CREDENTIAL_MARKER) {
            if credentials.is_some() {
                return Err(EtBootstrapError::InvalidResponse);
            }
            let line = std::str::from_utf8(line).map_err(|_| EtBootstrapError::InvalidResponse)?;
            credentials = Some(
                EtSessionCredentials::parse(line).map_err(|_| EtBootstrapError::InvalidResponse)?,
            );
        }
    }
    Ok(credentials)
}

struct BootstrapLease<'a> {
    registry: &'a SshConnectionRegistry,
    id: String,
    consumer: ConnectionConsumer,
}

impl Drop for BootstrapLease<'_> {
    fn drop(&mut self) {
        self.registry.release(&self.id, &self.consumer);
    }
}

async fn run(
    context: &EtBootstrapContext,
    consumer: ConnectionConsumer,
    ssh: SshConfig,
    command: &str,
    stdin: Zeroizing<Vec<u8>>,
    timeout: Duration,
) -> Result<SshSecretCommandOutput, EtBootstrapError> {
    let mut client = SshTransportClient::new(ssh);
    if let Some(handler) = &context.prompt_handler {
        client = client.with_prompt_handler(handler.clone());
    }
    if let Some(resolver) = &context.managed_key_resolver {
        client = client.with_managed_key_resolver(resolver.clone());
    }
    tokio::time::timeout(timeout, async {
        let connection = client
            .connect_dedicated_node_with_registry(context.registry.clone(), consumer.clone())
            .await?;
        let _lease = BootstrapLease {
            registry: &context.registry,
            id: connection.connection_id().into(),
            consumer,
        };
        // This exec channel owns the key-bearing stdin and sends EOF before reading the response.
        connection
            .run_command_capture_with_stdin(command, stdin, timeout, MAX_BOOTSTRAP_OUTPUT)
            .await
    })
    .await
    .map_err(|_| EtBootstrapError::TimedOut)?
    .map_err(|error| match error {
        SshTransportError::Timeout => EtBootstrapError::TimedOut,
        other => EtBootstrapError::Ssh(other.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_quotes_arguments_and_keeps_credentials_on_stdin() {
        const KEY: &str = "0123456789abcdefghijklmnopqrstuv";
        let marker = format!("IDPASSKEY:EtClient12345678/{KEY}");
        let output = SshSecretCommandOutput {
            stdout: Zeroizing::new(format!("login banner\n{marker}\r\n").into_bytes()),
            stderr: Zeroizing::new(Vec::new()),
            exit_code: Some(0),
            truncated: false,
        };
        let credentials = response(&output).unwrap().unwrap();
        let command = command(
            "/opt/et's bin/etterminal",
            Some("/tmp/et fifo"),
            Some(("::1", 2022)),
        )
        .unwrap();
        assert_eq!(
            command,
            "'/opt/et'\\''s bin/etterminal' --verbose=0 --serverfifo='/tmp/et fifo' --jump --dsthost='::1' --dstport='2022'"
        );
        assert_eq!(
            bootstrap_stdin(&credentials, "xterm-256color").as_slice(),
            b"EtClient12345678/0123456789abcdefghijklmnopqrstuv_xterm-256color\n"
        );
        assert!(!format!("{credentials:?}").contains(KEY));
        let duplicate = SshSecretCommandOutput {
            stderr: Zeroizing::new(marker.into_bytes()),
            ..output
        };
        assert_eq!(
            response(&duplicate).unwrap_err(),
            EtBootstrapError::InvalidResponse
        );
        assert!(
            EtSessionCredentials::parse(
                "IDPASSKEY:EtClient12345678/0123456789abcdefghijklmnopqrstu_"
            )
            .is_err()
        );
    }
}
