use std::{future::Future, sync::Arc, time::Duration};

use oxideterm_network_proxy::tcp::{UpstreamProxyConfig, dial_initial_tcp};
use suppaftp::{
    FtpError,
    tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream},
    types::{FileType, Mode},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{Error, Result};

pub(crate) type Stream = AsyncRustlsFtpStream;
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Security {
    Plain,
    ExplicitTls,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveMode {
    Auto,
    Epsv,
    Pasv,
}

/// A phase identifies a group of commands when the transport executes them atomically.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectStage {
    Network,
    Greeting,
    ExplicitTls,
    Login,
    DataProtection,
    Binary,
    Passive,
    Features,
    Directory,
}

impl std::fmt::Display for ConnectStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Network => "TCP",
            Self::Greeting => "FTP",
            Self::ExplicitTls => "AUTH TLS",
            Self::DataProtection => "PBSZ 0 / PROT P",
            Self::Login => "USER / PASS",
            Self::Binary => "TYPE I",
            Self::Passive => "EPSV",
            Self::Features => "FEAT",
            Self::Directory => "PWD",
        })
    }
}

pub struct ConnectOptions {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Zeroizing<String>,
    pub security: Security,
    pub passive_mode: PassiveMode,
    pub timeout: Duration,
    pub proxy: Option<UpstreamProxyConfig>,
}

impl std::fmt::Debug for ConnectOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectOptions")
            .field("security", &self.security)
            .finish_non_exhaustive()
    }
}

pub struct FtpSession {
    pub(crate) stream: Option<Stream>,
    pub(crate) audit_context: Option<oxideterm_audit::AuditContext>,
    pub(crate) home: String,
    pub(crate) machine_listing: bool,
    pub(crate) pending_upload: Option<String>,
}

impl FtpSession {
    /// A transfer keeps its physical FTP session identity while inheriting the task's request.
    pub fn with_audit_request(mut self, request: Option<&oxideterm_audit::AuditContext>) -> Self {
        if let (Some(owner), Some(request)) = (&self.audit_context, request) {
            self.audit_context = Some(owner.with_request(request));
        }
        self
    }

    pub(crate) fn audit_operation(
        &self,
        action: &str,
        detail: &str,
    ) -> oxideterm_audit::AuditOperation {
        oxideterm_audit::AuditOperation::in_request(
            self.audit_context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            action,
            Some(detail),
        )
    }

    pub async fn connect(options: &ConnectOptions, cancel: &CancellationToken) -> Result<Self> {
        Self::connect_with_tls(options, cancel, None).await
    }

    pub(crate) async fn connect_with_tls(
        options: &ConnectOptions,
        cancel: &CancellationToken,
        tls: Option<Arc<rustls::ClientConfig>>,
    ) -> Result<Self> {
        let audit_context = oxideterm_audit::AuditContext::current().map(|context| {
            context
                .session(
                    if options.security == Security::Plain {
                        "ftp"
                    } else {
                        "ftps"
                    },
                    &format!("{}@{}:{}", options.username, options.host, options.port),
                )
                .consumer()
        });

        if options.host.trim().is_empty()
            || options.port == 0
            || options.timeout.is_zero()
            || options.host.contains(['\r', '\n', '\0'])
            || options.username.contains(['\r', '\n', '\0'])
            || options.password.contains(['\r', '\n', '\0'])
        {
            return Err(Error::InvalidInput);
        }
        let mut stage = ConnectStage::Network;
        let establish = async {
            let tcp = dial_initial_tcp(
                &options.host,
                options.port,
                options.timeout.as_secs().max(1),
                options.proxy.as_ref(),
            )
            .await
            .map_err(|_| Error::Protocol)?;
            // A proxy's address family says nothing about its destination. Never
            // resolve a proxied hostname locally just to decide on a fallback.
            let target_ipv4 = if options.proxy.is_some() {
                options.host.parse::<std::net::Ipv4Addr>().is_ok()
            } else {
                tcp.peer_addr().is_ok_and(|addr| addr.is_ipv4())
            };
            let target_host = options.host.clone();
            let proxy = options.proxy.clone();
            let seconds = options.timeout.as_secs().max(1);
            stage = ConnectStage::Greeting;
            let mut stream = Stream::connect_with_stream(tcp)
                .await?
                .passive_stream_builder(move |address| {
                    let host = target_host.clone();
                    let proxy = proxy.clone();
                    Box::pin(async move {
                        // PASV/EPSV supply only the port. The control socket's peer may
                        // be a proxy, and a server-supplied address must not redirect us.
                        dial_initial_tcp(&host, address.port(), seconds, proxy.as_ref())
                            .await
                            .map_err(|error| {
                                tracing::warn!(
                                    host = %host,
                                    data_port = address.port(),
                                    stage = "passive_data_dial",
                                    via_proxy = proxy.is_some(),
                                    error = %error,
                                    "FTP passive data connection dial failed"
                                );
                                FtpError::ConnectionError(std::io::Error::other(
                                    "FTP data connection failed",
                                ))
                            })
                    })
                });
            if options.security == Security::ExplicitTls {
                // Some servers reject PBSZ before login (RFC 4217 §12.1). Only a verified
                // control connection can reach login, and only PROT P unlocks transfers.
                stage = ConnectStage::ExplicitTls;
                let tls = match tls {
                    Some(config) => config,
                    None => system_tls()?,
                };
                let control = stream
                    .into_secure_control(
                        AsyncRustlsConnector::from(tokio_rustls::TlsConnector::from(tls)),
                        &options.host,
                    )
                    .await?;
                stage = ConnectStage::Login;
                let control = control.login(&options.username, &options.password).await?;
                stage = ConnectStage::DataProtection;
                stream = control.protect_data().await?;
            } else {
                stage = ConnectStage::Login;
                stream
                    .login(options.username.as_str(), options.password.as_str())
                    .await?;
            }
            stage = ConnectStage::Binary;
            stream.transfer_type(FileType::Binary).await?;
            if options.passive_mode == PassiveMode::Pasv {
                stream.set_mode(Mode::Passive);
            } else {
                stage = ConnectStage::Passive;
                // Only the initial probe can fall back. Never replay a data command
                // or reinterpret a 550 from a file operation as an EPSV failure.
                match stream
                    .custom_command("EPSV", &[suppaftp::Status::ExtendedPassiveMode])
                    .await
                {
                    Ok(_) => stream.set_mode(Mode::ExtendedPassive),
                    Err(FtpError::UnexpectedResponse(r))
                        if options.passive_mode == PassiveMode::Auto
                            && (matches!(r.status as u32, 500 | 501 | 502 | 504 | 522)
                                || (target_ipv4 && r.status as u32 == 550)) =>
                    {
                        tracing::debug!(
                            host = %options.host,
                            port = options.port,
                            status = r.status as u32,
                            "FTP server rejected EPSV; falling back to PASV"
                        );
                        stream.set_mode(Mode::Passive)
                    }
                    Err(error) => return Err(Error::from(error)),
                }
            }
            stage = ConnectStage::Features;
            let machine_listing = match stream.feat().await {
                Ok(features) => features.keys().any(|name| {
                    name.eq_ignore_ascii_case("MLST") || name.eq_ignore_ascii_case("MLSD")
                }),
                Err(FtpError::UnexpectedResponse(r))
                    if matches!(r.status as u32, 500 | 502 | 504) =>
                {
                    false
                }
                Err(error) => return Err(Error::from(error)),
            };
            stage = ConnectStage::Directory;
            let home = stream.pwd().await?;
            Ok(Self {
                audit_context,
                stream: Some(stream),
                home,
                machine_listing,
                pending_upload: None,
            })
        };
        let outcome = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            result = tokio::time::timeout(options.timeout, establish) => result.unwrap_or(Err(Error::Timeout)),
        };
        // Only sanitized protocol errors cross the connection boundary. The single
        // deadline still covers all phases, including the original TCP dial.
        let outcome = outcome.map_err(|error| match error {
            Error::Cancelled | Error::Tls => error,
            source => Error::Connection {
                stage,
                source: Box::new(source),
            },
        });
        match &outcome {
            Ok(session) => tracing::info!(
                host = %options.host,
                port = options.port,
                security = ?options.security,
                machine_listing = session.machine_listing,
                "FTP session connected"
            ),
            Err(error) => tracing::warn!(
                host = %options.host,
                port = options.port,
                security = ?options.security,
                via_proxy = options.proxy.is_some(),
                stage = ?stage,
                error = %error,
                "FTP session connection failed"
            ),
        }
        outcome
    }

    pub fn home(&self) -> &str {
        &self.home
    }
    pub fn is_reusable(&self) -> bool {
        self.stream.is_some()
    }

    /// A failed data exchange needs a fresh connection to remove its staging file.
    pub fn take_pending_upload(&mut self) -> Option<String> {
        self.pending_upload.take()
    }

    pub(crate) async fn operate<T, F, Fut>(
        &mut self,
        cancel: &CancellationToken,
        deadline: Option<Duration>,
        action: F,
    ) -> Result<T>
    where
        F: FnOnce(Stream) -> Fut,
        Fut: Future<Output = Result<(Stream, T)>>,
    {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let stream = self.stream.take().ok_or(Error::Disconnected)?;
        // Restore a connection only after the complete command/transfer reply.
        // Dropping this future, cancelling it, or timing out closes the socket.
        let operation = async {
            match deadline {
                Some(duration) => tokio::time::timeout(duration, action(stream))
                    .await
                    .map_err(|_| Error::Timeout)?,
                None => action(stream).await,
            }
        };
        let (stream, value) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            result = operation => result?,
        };
        self.stream = Some(stream);
        Ok(value)
    }

    pub async fn disconnect(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), stream.quit()).await;
        }
    }

    pub async fn mkdir(&mut self, path: &str, cancel: &CancellationToken) -> Result<()> {
        self.mkdir_inner(path, cancel, false).await
    }

    pub(crate) async fn mkdir_inner(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        accept_existing: bool,
    ) -> Result<()> {
        let audit = self.audit_operation("file_mkdir", path);
        let result = async {
            validate_path(path)?;
            let conflict = self
                .operate(cancel, Some(COMMAND_TIMEOUT), |mut stream| async move {
                    match stream.mkdir(path).await {
                        Ok(_) => Ok((stream, None)),
                        // Only a complete negative MKD reply leaves the control stream in sync.
                        Err(suppaftp::FtpError::UnexpectedResponse(reply))
                            if accept_existing && matches!(reply.status as u32, 521 | 550) =>
                        {
                            Ok((stream, Some(reply.status as u32)))
                        }
                        Err(error) => Err(Error::from(error)),
                    }
                })
                .await?;
            if let Some(status) = conflict
                && !self
                    .stat(path, cancel)
                    .await?
                    .is_some_and(|entry| entry.kind == crate::EntryKind::Directory)
            {
                return Err(Error::Server(status));
            }
            Ok(())
        }
        .await;
        if matches!(&result, Err(Error::Cancelled)) {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        } else {
            audit.result(&result);
        }
        result
    }

    pub async fn rename(&mut self, from: &str, to: &str, cancel: &CancellationToken) -> Result<()> {
        let audit = self.audit_operation("file_rename", &format!("{from} → {to}"));
        let result = async {
            validate_path(from)?;
            validate_path(to)?;
            self.operate(cancel, Some(COMMAND_TIMEOUT), |mut stream| async move {
                stream.rename(from, to).await?;
                Ok((stream, ()))
            })
            .await
        }
        .await;
        if matches!(&result, Err(Error::Cancelled)) {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        } else {
            audit.result(&result);
        }
        result
    }

    pub async fn delete(
        &mut self,
        path: &str,
        directory: bool,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let audit = self.audit_operation("file_delete", path);
        let result = async {
            validate_path(path)?;
            self.operate(cancel, Some(COMMAND_TIMEOUT), |mut stream| async move {
                if directory {
                    stream.rmdir(path).await?;
                } else {
                    stream.rm(path).await?;
                }
                Ok((stream, ()))
            })
            .await
        }
        .await;
        if matches!(&result, Err(Error::Cancelled)) {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        } else {
            audit.result(&result);
        }
        result
    }
}

pub(crate) fn validate_path(path: &str) -> Result<()> {
    if path.is_empty() || path.contains(['\r', '\n', '\0']) {
        Err(Error::InvalidInput)
    } else {
        Ok(())
    }
}

fn system_tls() -> Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    if roots.is_empty() {
        return Err(Error::Tls);
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| Error::Tls)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}
