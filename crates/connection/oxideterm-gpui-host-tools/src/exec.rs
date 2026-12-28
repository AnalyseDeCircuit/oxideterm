//! Host Tools execution targets. A capture runs either on an SSH node or on
//! the machine running the application; both return the same output shape so
//! the per-tool parsers and delivery paths stay unchanged.

use crate::HostCaptureFailure;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use zeroize::Zeroizing;

use oxideterm_connection_monitor::{
    ResourceSampleError, ResourceSampleShell, ResourceSampler, ResourceSamplerFuture,
};
use oxideterm_ssh::{
    SshCommandOutput, SshConnectionHandle, SshSecretCommandOutput, SshTransportError,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[cfg(windows)]
mod windows;

/// Synthetic Host Tools connection id for the local machine.
pub const LOCAL_HOST_CONNECTION_ID: &str = "oxide-local-host";

/// Local OS in the same vocabulary as remote environment detection, so the
/// existing per-OS command builders select the local dialect unchanged.
pub fn local_host_os_type() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "freebsd" => "FreeBSD",
        "openbsd" => "OpenBSD",
        "netbsd" => "NetBSD",
        "solaris" => "SunOS",
        _ => "Linux",
    }
}

/// Where one Host Tools capture or action runs.
pub enum HostCommandTarget {
    Ssh(SshConnectionHandle),
    SshAction(SshConnectionHandle, oxideterm_ssh::SshTransportIdentity),
    SshSnapshot(SshConnectionHandle, Arc<oxideterm_ssh::SshSnapshotShell>),
    Local,
}

impl From<SshTransportError> for HostCaptureFailure {
    fn from(error: SshTransportError) -> Self {
        match error {
            SshTransportError::CommandOutcomeUnknown => Self::OutcomeUnknown,
            _ => Self::NotSubmitted,
        }
    }
}

impl HostCommandTarget {
    pub async fn run_command_capture(
        &self,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<SshCommandOutput, ()> {
        self.capture_observed(command, timeout, max_output_size, &mut Default::default())
            .await
            .map_err(|_| ())
    }

    pub(super) async fn capture_observed(
        &self,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
        report: &mut oxideterm_ssh::SshSnapshotDiagnostics,
    ) -> Result<SshCommandOutput, HostCaptureFailure> {
        let (handle, shell, expected) = match self {
            Self::Ssh(handle) => (handle, None, None),
            Self::SshAction(handle, transport) => (handle, None, Some(transport)),
            Self::SshSnapshot(handle, shell) => (handle, Some(shell.as_ref()), None),
            Self::Local => {
                return run_local_command_capture(command, timeout, max_output_size).await;
            }
        };
        handle
            .capture_command_observed(shell, expected, command, timeout, max_output_size, report)
            .await
            .map_err(Into::into)
    }

    /// Secret-bearing capture: the payload travels on stdin, never in argv.
    pub(super) async fn run_secret_command_capture_with_stdin(
        &self,
        command: &str,
        stdin: Zeroizing<Vec<u8>>,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<SshSecretCommandOutput, ()> {
        self.capture_input_observed(
            command,
            stdin,
            timeout,
            max_output_size,
            &mut Default::default(),
        )
        .await
        .map_err(|_| ())
    }

    pub(super) async fn capture_input_observed(
        &self,
        command: &str,
        stdin: Zeroizing<Vec<u8>>,
        timeout: Duration,
        max_output_size: usize,
        report: &mut oxideterm_ssh::SshSnapshotDiagnostics,
    ) -> Result<SshSecretCommandOutput, HostCaptureFailure> {
        let handle = match self {
            Self::Ssh(handle) | Self::SshSnapshot(handle, _) => handle,
            Self::SshAction(..) => return Err(HostCaptureFailure::NotSubmitted),
            Self::Local => {
                return run_local_secret_capture_with_stdin(
                    command,
                    stdin,
                    timeout,
                    max_output_size,
                )
                .await;
            }
        };
        handle
            .capture_host_input(command, stdin, timeout, max_output_size, report)
            .await
            .map_err(Into::into)
    }
}

/// Executes a generated command line through the local shell the way an SSH
/// exec would on that platform: `cmd.exe` on Windows (the line already carries
/// the PowerShell invocation) and `sh` elsewhere.
async fn run_local_command_capture(
    command: &str,
    timeout: Duration,
    max_output_size: usize,
) -> Result<SshCommandOutput, HostCaptureFailure> {
    let capture = run_local_capture(command, None, timeout, max_output_size).await?;
    Ok(SshCommandOutput {
        stdout: String::from_utf8_lossy(&capture.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&capture.stderr).into_owned(),
        exit_code: capture.exit_code,
        truncated: capture.truncated,
    })
}

/// Local variant of the SSH secret capture: the payload is written to the
/// child's stdin while both output streams are drained, so a command that
/// echoes or blocks on stdin cannot deadlock the capture.
async fn run_local_secret_capture_with_stdin(
    command: &str,
    stdin: Zeroizing<Vec<u8>>,
    timeout: Duration,
    max_output_size: usize,
) -> Result<SshSecretCommandOutput, HostCaptureFailure> {
    let capture = run_local_capture(command, Some(stdin), timeout, max_output_size).await?;
    Ok(SshSecretCommandOutput {
        stdout: capture.stdout,
        stderr: capture.stderr,
        exit_code: capture.exit_code,
        truncated: capture.truncated,
    })
}

struct LocalCapture {
    stdout: Zeroizing<Vec<u8>>,
    stderr: Zeroizing<Vec<u8>>,
    exit_code: Option<i32>,
    truncated: bool,
}

async fn run_local_capture(
    command: &str,
    stdin: Option<Zeroizing<Vec<u8>>>,
    timeout: Duration,
    max_output_size: usize,
) -> Result<LocalCapture, HostCaptureFailure> {
    use HostCaptureFailure::{NotSubmitted, OutcomeUnknown};
    let line = command.trim_end_matches(['\r', '\n']);
    let mut process = local_shell_command(line);
    if stdin.is_some() {
        process.stdin(std::process::Stdio::piped());
    } else {
        process.stdin(std::process::Stdio::null());
    }
    process
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let child = process.spawn().map_err(|_| NotSubmitted)?;
    // Dropping the capture future is a cancellation, not a timeout: `kill_on_drop`
    // only ends the shell, so the guard ends the tree the same way the timeout
    // path does.
    let mut child = LocalCaptureChild::new(child).map_err(|_| OutcomeUnknown)?;
    let mut stdin_pipe = child.child.stdin.take();
    let stdout = child.child.stdout.take().ok_or(OutcomeUnknown)?;
    let stderr = child.child.stderr.take().ok_or(OutcomeUnknown)?;
    // Both streams share one budget, matching the SSH capture limit.
    let budget = Arc::new(AtomicUsize::new(max_output_size));
    // EOF is not process completion: commands may redirect both streams and keep running.
    let reads = tokio::time::timeout(timeout, async {
        let output = tokio::join!(
            write_local_stdin(stdin_pipe.take(), stdin),
            read_capped(stdout, budget.clone()),
            read_capped(stderr, budget.clone()),
        );
        let status = child.child.wait().await;
        (output, status)
    })
    .await;
    let ((_, stdout, stderr), status) = match reads {
        Ok(read) => read,
        Err(_) => {
            // A Windows capture is `cmd /C powershell …`; killing only the
            // shell leaves the PowerShell running its hung CIM call.
            child.kill_tree().await;
            return Err(OutcomeUnknown);
        }
    };
    let status = status.map_err(|_| OutcomeUnknown)?;
    child.disarm();
    let (stdout, stdout_truncated) = stdout;
    let (stderr, stderr_truncated) = stderr;
    Ok(LocalCapture {
        stdout: Zeroizing::new(stdout),
        stderr: Zeroizing::new(stderr),
        exit_code: status.code(),
        truncated: stdout_truncated || stderr_truncated,
    })
}

async fn write_local_stdin(
    mut pipe: Option<tokio::process::ChildStdin>,
    stdin: Option<Zeroizing<Vec<u8>>>,
) {
    let (Some(mut pipe), Some(stdin)) = (pipe.take(), stdin) else {
        return;
    };
    let _ = pipe.write_all(&stdin).await;
    let _ = pipe.shutdown().await;
}

/// Runs profiler samples as one-shot local captures. SSH profilers keep a
/// dedicated shell per connection; the local machine instead pays one process
/// spawn per sample, which the 10 s sampling interval makes acceptable.
pub struct LocalResourceSampler;

impl ResourceSampler for LocalResourceSampler {
    fn open_shell<'a>(
        &'a self,
        init_command: &'a str,
        _timeout: Duration,
    ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
        // The SSH profile types the init line into its persistent shell. A
        // local sample runs one command per process, so interactive setup is
        // pointless: the Windows `set PROMPT=` would even swallow the whole
        // `cmd /C` line as its assignment value and the PowerShell command
        // would never run. Only the POSIX locale exports affect the numeric
        // parsers, so the init line survives on Unix alone.
        let init = if cfg!(windows) {
            String::new()
        } else {
            init_command
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        };
        Box::pin(async move {
            let pwsh = local_pwsh_available();
            Ok(Box::new(LocalResourceSampleShell { init, pwsh }) as Box<dyn ResourceSampleShell>)
        })
    }
}

/// PowerShell 5.1 rejects `Get-Process -IncludeUserName` without elevation,
/// which blanks the process user column, while pwsh 7 fills user names for the
/// caller's own processes. Running pwsh also avoids paying the 5.1 startup
/// before the sample's own interpreter. The swap stays inside the sampling
/// shell; one-shot capture and action commands keep their generated 5.1 line.
fn local_sample_line(command: &str, pwsh: bool) -> String {
    if pwsh && cfg!(windows) {
        if let Some(rest) = command.strip_prefix("powershell ") {
            return format!("pwsh {rest}");
        }
    }
    command.to_string()
}

/// Probes `pwsh` on PATH once per process. `where.exe` costs a few
/// milliseconds; spawning pwsh itself would cost a full interpreter start.
fn local_pwsh_available() -> bool {
    static CACHE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("where")
                .arg("pwsh")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .creation_flags(LOCAL_HOST_COMMAND_CREATE_NO_WINDOW)
                .output()
                .map(|output| output.status.success() && !output.stdout.is_empty())
                .unwrap_or(false)
        }
        #[cfg(not(windows))]
        {
            false
        }
    })
}

struct LocalResourceSampleShell {
    /// Shell setup statements the sample command must run first.
    init: String,
    /// Whether the sample interpreter may be swapped to pwsh (see
    /// `local_sample_line`).
    pwsh: bool,
}

impl ResourceSampleShell for LocalResourceSampleShell {
    fn sample_until<'a>(
        &'a mut self,
        command: &'a str,
        end_marker: &'a str,
        timeout: Duration,
        max_output_size: usize,
    ) -> ResourceSamplerFuture<'a, Result<String, ResourceSampleError>> {
        Box::pin(async move {
            let line = if self.init.is_empty() {
                local_sample_line(command, self.pwsh)
            } else {
                format!("{}; {command}", self.init)
            };
            let output = run_local_command_capture(&line, timeout, max_output_size)
                .await
                .map_err(|_| ResourceSampleError::Failed("Local sample capture failed.".into()))?;
            // A local sample owns a fresh process, so a truncated read never
            // leaves the channel unusable; only the sample itself is dropped.
            if output.truncated {
                return Err(ResourceSampleError::OutputLimit {
                    channel_reusable: true,
                });
            }
            if output.exit_code.is_some_and(|code| code != 0) {
                return Err(ResourceSampleError::Failed(
                    "Local sample command failed.".into(),
                ));
            }
            if !output
                .stdout
                .lines()
                .any(|line| line.trim_end_matches('\r') == end_marker)
            {
                return Err(ResourceSampleError::Failed(
                    "Local sample ended without its completion marker.".into(),
                ));
            }
            #[cfg(target_os = "macos")]
            let mut output = output;
            #[cfg(target_os = "macos")]
            if command.contains("===CPU_DIRECT===") {
                let counters = oxideterm_connection_monitor::macos_cpu_counters()
                    .map_err(ResourceSampleError::Failed)?;
                if output.stdout.len() + counters.len() > max_output_size {
                    return Err(ResourceSampleError::OutputLimit {
                        channel_reusable: true,
                    });
                }
                let end = output
                    .stdout
                    .rfind(end_marker)
                    .expect("completion marker checked");
                output.stdout.insert_str(end, &counters);
            }
            Ok(output.stdout)
        })
    }

    fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(windows)]
const LOCAL_HOST_COMMAND_CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn local_shell_command(line: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        // Captures run from the GUI process, which has no console. Without
        // this flag every command flashes a console window for cmd.exe,
        // powershell.exe, and their children.
        // `COMSPEC` is the shell the session already owns; resolving `cmd`
        // through the CreateProcess search order would let an executable
        // beside the app shadow it.
        let shell = std::env::var_os("COMSPEC")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows\System32\cmd.exe"));
        let mut process = tokio::process::Command::new(shell);
        // The generated line already carries the quoting its own shell expects
        // (`-Command "..."`). `arg` would escape those quotes for the C
        // runtime and cmd would hand PowerShell a literal quoted string, so the
        // line is appended verbatim instead.
        process.arg("/D").arg("/C");
        process.raw_arg(line);
        // Attach to the job before the shell can create any descendants.
        process.creation_flags(LOCAL_HOST_COMMAND_CREATE_NO_WINDOW | 0x00000004);
        process
    }
    #[cfg(not(windows))]
    {
        let mut process = tokio::process::Command::new("sh");
        process.arg("-c").arg(line);
        // A process-group leader lets the timeout signal every descendant.
        process.process_group(0);
        process
    }
}

/// Owns one capture's process and ends its tree on cancellation.
///
/// Windows children join a kill-on-close job while suspended. Unix captures
/// own a process group. Neither cleanup path relies on a surviving parent shell.
struct LocalCaptureChild {
    child: tokio::process::Child,
    #[cfg(windows)]
    job: windows::CaptureJob,
    /// Cleared once the capture ends normally, so a finished child is not
    /// killed again on drop.
    armed: bool,
}

impl LocalCaptureChild {
    pub fn new(child: tokio::process::Child) -> Result<Self, ()> {
        #[cfg(windows)]
        let job = windows::CaptureJob::attach_and_resume(child.id().ok_or(())?).map_err(|_| ())?;
        Ok(Self {
            child,
            armed: true,
            #[cfg(windows)]
            job,
        })
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    async fn kill_tree(&mut self) {
        self.terminate_tree();
        let _ = self.child.wait().await;
        self.armed = false;
    }

    fn terminate_tree(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(not(windows))]
        if let Some(pid) = self.child.id() {
            let _ = unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
        let _ = self.child.start_kill();
    }
}

impl Drop for LocalCaptureChild {
    fn drop(&mut self) {
        if self.armed {
            self.terminate_tree();
        }
    }
}

/// Drains a stream to EOF while retaining at most the shared budget, so a
/// large capture cannot block the child on a full pipe.
async fn read_capped<R>(mut reader: R, budget: Arc<AtomicUsize>) -> (Vec<u8>, bool)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut output = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let keep = match budget.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                    Some(left.saturating_sub(read))
                }) {
                    Ok(previous) => previous.min(read),
                    Err(_) => 0,
                };
                if keep > 0 {
                    output.extend_from_slice(&chunk[..keep]);
                }
                if keep < read {
                    truncated = true;
                }
            }
        }
    }
    (output, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_capture_reports_output_and_exit_code() {
        let command = "echo oxide-local";
        let output = run_local_command_capture(command, Duration::from_secs(10), 4096)
            .await
            .expect("local capture");
        assert_eq!(output.stdout.trim(), "oxide-local");
        assert_eq!(output.exit_code, Some(0));
        assert!(!output.truncated);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_capture_deadline_includes_waiting_after_output_closes() {
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            run_local_command_capture(
                "exec >/dev/null 2>&1; sleep 30",
                Duration::from_millis(100),
                1024,
            ),
        )
        .await
        .expect("capture must enforce its deadline after EOF");
        assert!(
            matches!(result, Err(HostCaptureFailure::OutcomeUnknown)),
            "a process that already closed its output may have completed its action"
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn cancelling_local_capture_terminates_powershell_descendants() {
        use ::windows::Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0},
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!(
            "$p=Start-Process powershell -ArgumentList '-NoProfile -Command Start-Sleep 60' -PassThru -WindowStyle Hidden; [IO.File]::WriteAllText('{}',[string]$p.Id); Start-Sleep 60",
            pid_file.to_string_lossy().replace('\'', "''")
        );
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(
            script
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let worker = tokio::spawn(async move {
            run_local_command_capture(
                &format!("powershell -NoProfile -EncodedCommand {encoded}"),
                Duration::from_secs(30),
                1024,
            )
            .await
        });
        let pid: u32 = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Ok(pid) = std::fs::read_to_string(&pid_file)
                    && let Ok(pid) = pid.trim().parse()
                {
                    break pid;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("descendant must start");
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).unwrap() };
        worker.abort();
        assert!(worker.await.unwrap_err().is_cancelled());
        let stopped = unsafe { WaitForSingleObject(process, 5000) };
        unsafe {
            let _ = CloseHandle(process);
        }
        assert_eq!(
            stopped, WAIT_OBJECT_0,
            "capture cancellation must end its descendant"
        );
    }

    #[tokio::test]
    async fn local_capture_truncates_at_the_shared_budget() {
        let command = if cfg!(windows) {
            "for /L %i in (1,1,2000) do @echo 0123456789"
        } else {
            "i=0; while [ $i -lt 2000 ]; do echo 0123456789; i=$((i+1)); done"
        };
        let output = run_local_command_capture(command, Duration::from_secs(30), 64)
            .await
            .expect("local capture");
        assert!(output.truncated);
        assert!(output.stdout.len() + output.stderr.len() <= 64);
    }

    #[tokio::test]
    #[cfg(windows)]
    async fn local_capture_preserves_embedded_double_quotes() {
        // Generated Windows commands carry `-Command "..."` scripts. Escaping
        // the embedded quotes a second time made cmd hand PowerShell a literal
        // string, which PowerShell printed instead of running.
        let output = run_local_command_capture(
            "powershell -NoProfile -NonInteractive -Command \"Write-Output ('oxide'+'-quoted')\"",
            Duration::from_secs(30),
            4096,
        )
        .await
        .expect("local capture");
        assert_eq!(output.stdout.trim(), "oxide-quoted");
    }
}
