// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{fmt, path::Path, process::Stdio, time::Duration};

#[cfg(target_os = "macos")]
use std::path::PathBuf;

use tempfile::TempDir;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};
use zeroize::Zeroizing;

use crate::{
    X11AuthCommand, X11AuthorityEnvironment, X11AuthorityFile, X11ForwardConfig, X11ForwardPlan,
    X11ForwardPolicy, X11ForwardTrust, X11ForwardingError, X11LocalEndpoint, X11Result,
    X11SshRequest, parse_xauth_list,
};

const XAUTH_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const XAUTH_OUTPUT_LIMIT_BYTES: usize = 256 * 1024;
const XAUTH_EXPIRY_GRACE_SECONDS: u64 = 60;
const MAX_XAUTH_TIMEOUT_SECONDS: u64 = u32::MAX as u64;
#[cfg(target_os = "macos")]
const XQUARTZ_READY_TIMEOUT: Duration = Duration::from_secs(8);

pub struct X11PreparedForwarding {
    pub endpoint: X11LocalEndpoint,
    pub auth: crate::X11AuthMaterial,
    pub request: X11SshRequest,
    pub acceptance_timeout: Option<Duration>,
}

impl fmt::Debug for X11PreparedForwarding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("X11PreparedForwarding")
            .field("endpoint", &"<device-local endpoint>")
            .field("auth", &"<redacted>")
            .field("request", &self.request)
            .field("acceptance_timeout", &self.acceptance_timeout)
            .finish()
    }
}

/// Resolves device-local X11 authority for one terminal without persisting cookies.
pub async fn prepare_x11_forwarding(policy: X11ForwardPolicy) -> X11Result<X11PreparedForwarding> {
    #[cfg(target_os = "macos")]
    {
        prepare_x11_forwarding_macos(policy).await
    }

    #[cfg(windows)]
    {
        crate::windows::prepare_external(policy).await
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let display_value = resolve_process_display().await?;
        prepare_x11_forwarding_for_display(display_value, policy).await
    }
}

pub(crate) async fn prepare_x11_forwarding_for_display(
    display_value: String,
    policy: X11ForwardPolicy,
) -> X11Result<X11PreparedForwarding> {
    let environment =
        X11AuthorityEnvironment::from_values(Some(display_value), std::env::var("XAUTHORITY").ok());
    let display = environment.parse_display()?;
    let endpoint = display.local_endpoint()?;
    let config = X11ForwardConfig::new(display).with_policy(policy);
    let plan = match policy.trust {
        X11ForwardTrust::Trusted => prepare_trusted_plan(config, &environment).await?,
        X11ForwardTrust::Untrusted => prepare_untrusted_plan(config).await?,
    };
    let acceptance_timeout = policy.timeout_millis.map(Duration::from_millis);
    Ok(X11PreparedForwarding {
        endpoint,
        request: plan.ssh_request(),
        auth: plan.auth,
        acceptance_timeout,
    })
}

#[cfg(any(target_os = "macos", test))]
fn recoverable_xquartz_error(error: &X11ForwardingError) -> bool {
    matches!(
        error,
        X11ForwardingError::MissingDisplay
            | X11ForwardingError::MissingAuthEntry
            | X11ForwardingError::AuthorityFileUnavailable(_)
            | X11ForwardingError::XauthFailed(_)
            | X11ForwardingError::XauthTimedOut
    )
}

#[cfg(target_os = "macos")]
async fn prepare_x11_forwarding_macos(
    policy: X11ForwardPolicy,
) -> X11Result<X11PreparedForwarding> {
    use crate::macos_xquartz::{Readiness, ensure_ready, launchd_socket, xquartz_is_installed};
    use tokio::time::{Instant, timeout_at};

    let deadline = Instant::now() + XQUARTZ_READY_TIMEOUT;
    let classify_failure = |error| {
        if matches!(error, X11ForwardingError::MissingDisplay) && !xquartz_is_installed() {
            X11ForwardingError::LocalServerNotInstalled
        } else {
            error
        }
    };
    let display = timeout_at(deadline, resolve_process_display())
        .await
        .unwrap_or(Err(X11ForwardingError::MissingDisplay))
        .map_err(classify_failure)?;
    let Some(socket) = launchd_socket(&display) else {
        return prepare_x11_forwarding_for_display(display, policy).await;
    };

    // Only readiness is shared. Trusted cookies are resolved anew, and each
    // untrusted request owns its temporary authority file and expiry.
    let readiness = ensure_ready(socket, deadline, false)
        .await
        .map_err(classify_failure)?;
    let authorize = || async {
        timeout_at(
            deadline,
            prepare_x11_forwarding_for_display(display.clone(), policy),
        )
        .await
        .map_err(|_| X11ForwardingError::XauthTimedOut)?
    };
    match authorize().await {
        Err(first)
            if readiness == Readiness::Cached
                && recoverable_xquartz_error(&first)
                && Instant::now() < deadline =>
        {
            // The server can restart between the warm check and authorization.
            if ensure_ready(socket, deadline, true).await.is_err() {
                return Err(first);
            }
            authorize().await
        }
        result => result,
    }
}

async fn prepare_trusted_plan(
    config: X11ForwardConfig,
    environment: &X11AuthorityEnvironment,
) -> X11Result<X11ForwardPlan> {
    let resolver = crate::X11LocalAuthorityResolver::new(
        environment.clone(),
        crate::X11AuthorityMatchContext::new(),
    );
    if let Ok(path) = resolver.authority_path()
        && let Ok(bytes) = tokio::fs::read(path).await.map(Zeroizing::new)
        && let Ok(entries) = crate::parse_xauthority_file(bytes.as_slice())
        && let Ok(plan) = X11ForwardPlan::from_binary_authority_entries(
            config.clone(),
            &entries,
            &resolver.context,
        )
    {
        return Ok(plan);
    }

    let output = run_xauth(environment.xauth_list_command()?).await?;
    let text = std::str::from_utf8(output.as_slice())
        .map_err(|error| X11ForwardingError::XauthFailed(error.to_string()))?;
    X11ForwardPlan::from_xauth_entries(config, &parse_xauth_list(text)?)
}

async fn prepare_untrusted_plan(config: X11ForwardConfig) -> X11Result<X11ForwardPlan> {
    let temp_dir = secure_xauth_temp_dir()?;
    let authority_path = temp_dir.path().join("authority");
    let expiry_seconds = xauth_expiry_seconds(config.policy.timeout_millis);
    let program = xauth_program();
    run_xauth(X11AuthCommand {
        program: program.clone(),
        args: untrusted_generate_args(&authority_path, &config.local_display, expiry_seconds),
    })
    .await?;
    #[cfg(unix)]
    tokio::fs::set_permissions(
        &authority_path,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .await
    .map_err(|error| X11ForwardingError::AuthorityFileUnavailable(error.to_string()))?;
    let output = run_xauth(X11AuthCommand {
        program,
        args: X11AuthCommand::list(
            &config.local_display,
            X11AuthorityFile::Path(authority_path.to_string_lossy().into_owned()),
        )
        .args,
    })
    .await?;
    let text = std::str::from_utf8(output.as_slice())
        .map_err(|error| X11ForwardingError::XauthFailed(error.to_string()))?;
    // The temporary file is removed on return; the X server retains its timed authorization.
    let plan = X11ForwardPlan::from_xauth_entries(config, &parse_xauth_list(text)?)?;
    drop(temp_dir);
    Ok(plan)
}

fn secure_xauth_temp_dir() -> X11Result<TempDir> {
    tempfile::Builder::new()
        .prefix("oxideterm-x11-")
        .tempdir()
        .map_err(|error| X11ForwardingError::AuthorityFileUnavailable(error.to_string()))
}

pub(crate) fn xauth_expiry_seconds(timeout_millis: Option<u64>) -> Option<u64> {
    timeout_millis.map(|millis| {
        // Keep the local authorization alive slightly longer than route admission,
        // and clamp to the X SECURITY extension's 32-bit timeout field.
        millis
            .div_ceil(1_000)
            .max(1)
            .saturating_add(XAUTH_EXPIRY_GRACE_SECONDS)
            .min(MAX_XAUTH_TIMEOUT_SECONDS)
    })
}

fn untrusted_generate_args(
    authority_path: &Path,
    display: &crate::X11Display,
    timeout_seconds: Option<u64>,
) -> Vec<String> {
    let mut args = vec![
        "-f".to_string(),
        authority_path.to_string_lossy().into_owned(),
        "generate".to_string(),
        display.xauth_query_display(),
        "MIT-MAGIC-COOKIE-1".to_string(),
        "untrusted".to_string(),
    ];
    if let Some(timeout_seconds) = timeout_seconds {
        args.extend(["timeout".to_string(), timeout_seconds.to_string()]);
    }
    args
}

#[cfg(not(windows))]
async fn resolve_process_display() -> X11Result<String> {
    if let Ok(display) = std::env::var("DISPLAY")
        && !display.trim().is_empty()
    {
        let value = display.trim();
        #[cfg(not(target_os = "macos"))]
        return Ok(value.to_owned());

        #[cfg(target_os = "macos")]
        if crate::macos_xquartz::configured_display(value) {
            return Ok(value.to_owned());
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("/bin/launchctl");
        command.args(["getenv", "DISPLAY"]);
        // launchctl may also exit nonzero for an unset variable.
        if let Ok(output) = run_bounded_command(command).await
            && let Ok(display) = std::str::from_utf8(&output)
            && crate::macos_xquartz::configured_display(display.trim())
        {
            return Ok(display.trim().to_owned());
        }
        // A manually started server may be listening before the first login
        // that registers the XQuartz launch agent.
        if crate::macos_xquartz::display_zero_active().await {
            return Ok(":0".to_string());
        }
    }
    Err(X11ForwardingError::MissingDisplay)
}

fn xauth_program() -> String {
    #[cfg(target_os = "macos")]
    {
        let xquartz_xauth = PathBuf::from("/opt/X11/bin/xauth");
        if xquartz_xauth.is_file() {
            return xquartz_xauth.to_string_lossy().into_owned();
        }
    }
    "xauth".to_string()
}

async fn run_xauth(mut command: X11AuthCommand) -> X11Result<Zeroizing<Vec<u8>>> {
    if command.program == "xauth" {
        command.program = xauth_program();
    }
    let mut process = Command::new(&command.program);
    process.args(&command.args);
    run_bounded_command(process).await
}

async fn run_bounded_command(mut command: Command) -> X11Result<Zeroizing<Vec<u8>>> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| X11ForwardingError::XauthUnavailable(error.to_string()))?;
    let stdout = child.stdout.take().ok_or_else(|| {
        X11ForwardingError::XauthFailed("xauth stdout was not captured".to_string())
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        X11ForwardingError::XauthFailed("xauth stderr was not captured".to_string())
    })?;
    // Own both pipe reads in this future so cancellation, including an outer
    // preparation deadline, drops the readers and kills the child together.
    let (status, output, _stderr) = timeout(XAUTH_COMMAND_TIMEOUT, async {
        tokio::try_join!(
            async {
                child
                    .wait()
                    .await
                    .map_err(|error| X11ForwardingError::XauthFailed(error.to_string()))
            },
            read_bounded_output(stdout),
            read_bounded_output(stderr),
        )
    })
    .await
    .map_err(|_| X11ForwardingError::XauthTimedOut)??;
    if !status.success() {
        // Treat command output as sensitive because xauth may include authority records.
        return Err(X11ForwardingError::XauthFailed(format!(
            "process exited with {status}"
        )));
    }
    Ok(output)
}

async fn read_bounded_output<R>(reader: R) -> X11Result<Zeroizing<Vec<u8>>>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut output = Zeroizing::new(Vec::new());
    reader
        .take((XAUTH_OUTPUT_LIMIT_BYTES + 1) as u64)
        .read_to_end(&mut output)
        .await
        .map_err(|error| X11ForwardingError::XauthFailed(error.to_string()))?;
    if output.len() > XAUTH_OUTPUT_LIMIT_BYTES {
        return Err(X11ForwardingError::XauthOutputTooLarge(
            XAUTH_OUTPUT_LIMIT_BYTES,
        ));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untrusted_generation_preserves_authority_and_bounded_expiry() {
        let display = crate::X11Display::parse(":0").unwrap();
        for (millis, expected_seconds) in [
            (Some(1_200_000), Some(1_260)),
            (Some(u64::MAX), Some(4_294_967_295)),
            (None, None),
        ] {
            let seconds = xauth_expiry_seconds(millis);
            assert_eq!(seconds, expected_seconds);
            let mut expected = vec![
                "-f".to_string(),
                "/private/tmp/auth".to_string(),
                "generate".to_string(),
                ":0".to_string(),
                "MIT-MAGIC-COOKIE-1".to_string(),
                "untrusted".to_string(),
            ];
            if let Some(seconds) = expected_seconds {
                expected.extend(["timeout".to_string(), seconds.to_string()]);
            }
            assert_eq!(
                untrusted_generate_args(Path::new("/private/tmp/auth"), &display, seconds),
                expected,
                "timeout: {millis:?}"
            );
        }
    }

    #[test]
    fn prepared_forwarding_debug_redacts_both_cookies() {
        let auth = crate::X11AuthMaterial::with_fake_cookie(
            crate::X11AuthCookie::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            crate::X11AuthCookie::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap(),
        );
        let config = X11ForwardConfig::new(crate::X11Display::parse(":0").unwrap());
        let prepared = X11PreparedForwarding {
            endpoint: crate::X11LocalEndpoint::unix_socket_for_display(0),
            request: config.ssh_request(&auth),
            auth,
            acceptance_timeout: Some(Duration::from_secs(60)),
        };

        let debug = format!("{prepared:?}");
        assert!(!debug.contains("aaaaaaaa"));
        assert!(!debug.contains("bbbbbbbb"));
        assert!(!debug.contains("X11-unix"));
    }

    #[test]
    fn macos_xquartz_retry_predicate_excludes_invalid_display_and_missing_server() {
        assert!(recoverable_xquartz_error(
            &X11ForwardingError::MissingDisplay
        ));
        assert!(recoverable_xquartz_error(
            &X11ForwardingError::MissingAuthEntry
        ));
        assert!(recoverable_xquartz_error(
            &X11ForwardingError::XauthTimedOut
        ));
        assert!(!recoverable_xquartz_error(
            &X11ForwardingError::InvalidDisplay("invalid".into())
        ));
        assert!(!recoverable_xquartz_error(
            &X11ForwardingError::LocalServerNotInstalled
        ));
        assert!(!recoverable_xquartz_error(
            &X11ForwardingError::XauthUnavailable("missing".into())
        ));
    }
}
