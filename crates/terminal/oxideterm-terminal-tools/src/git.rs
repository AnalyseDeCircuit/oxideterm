// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_environment::*;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
#[cfg(windows)]
const TERMINAL_GIT_CREATE_NO_WINDOW: u32 = 0x08000000;
pub const TERMINAL_GIT_PROBE_TIMEOUT: Duration = Duration::from_secs(4);
pub const TERMINAL_GIT_BRANCH_LIST_TIMEOUT: Duration = Duration::from_secs(4);
pub const TERMINAL_GIT_AI_DIFF_TIMEOUT: Duration = Duration::from_secs(6);
pub async fn run_local_git_probe(cwd: &str) -> GitProbeOutcome {
    tokio::time::timeout(TERMINAL_GIT_PROBE_TIMEOUT, local_probe(cwd))
        .await
        .unwrap_or_else(|_| GitProbeOutcome::Error(GitProbeError::new("local git probe timed out")))
}
async fn local_probe(cwd: &str) -> GitProbeOutcome {
    let root =
        match run_local_git_command(cwd, &["rev-parse", "--show-toplevel", "--absolute-git-dir"])
            .await
        {
            Ok(output) => output,
            Err(LocalGitProbeError::GitMissing) => return GitProbeOutcome::GitUnavailable,
            Err(LocalGitProbeError::Timeout) => {
                return GitProbeOutcome::Error(oxideterm_environment::GitProbeError::new(
                    "local git probe timed out",
                ));
            }
            Err(LocalGitProbeError::Io) => {
                return GitProbeOutcome::Error(oxideterm_environment::GitProbeError::new(
                    "local git probe failed",
                ));
            }
        };
    if !root.success {
        return GitProbeOutcome::NotRepository;
    }
    let Some((root_path, git_dir)) = root.stdout.trim_end_matches(['\n', '\r']).rsplit_once('\n')
    else {
        return GitProbeOutcome::Error(GitProbeError::new("missing git directory"));
    };
    let operation = GitCommandOutput::success(
        git_operation_kind_from_git_dir(std::path::Path::new(git_dir))
            .map(GitOperationKind::as_str)
            .unwrap_or(""),
    );
    let root = GitCommandOutput::success(root_path.trim_end_matches('\r'));
    let status = match run_local_git_command(cwd, git_status_args()).await {
        Ok(output) if output.success => output,
        _ => return GitProbeOutcome::Error(GitProbeError::new("local git status failed")),
    };
    // Only trust porcelain headers. Detached, missing or ambiguous names still
    // need symbolic-ref and Git's repository-specific abbreviation of HEAD.
    let name = status
        .stdout
        .lines()
        .take_while(|line| line.starts_with("# "))
        .find_map(|line| line.strip_prefix("# branch.head "))
        .filter(|name| status.success && !matches!(*name, "" | "(detached)" | "(unknown)"));
    let branch = match name {
        Some(name) => GitCommandOutput::success(name),
        None => run_local_git_command(cwd, git_branch_args())
            .await
            .unwrap_or_else(|_| GitCommandOutput::failure("")),
    };
    let head = if branch.success && !branch.stdout.trim().is_empty() {
        GitCommandOutput::failure("")
    } else {
        run_local_git_command(cwd, git_head_args())
            .await
            .unwrap_or_else(|_| GitCommandOutput::failure(""))
    };

    interpret_git_command_outputs_with_status_and_operation(root, branch, head, status, operation)
}

pub async fn run_local_git_branch_list(cwd: &str) -> GitBranchListOutcome {
    tokio::time::timeout(TERMINAL_GIT_BRANCH_LIST_TIMEOUT, local_branch_list(cwd))
        .await
        .unwrap_or_else(|_| {
            GitBranchListOutcome::Error(GitProbeError::new("local git branch list timed out"))
        })
}
async fn local_branch_list(cwd: &str) -> GitBranchListOutcome {
    let branches = match run_local_git_command_with_timeout(
        cwd,
        git_branch_list_args(),
        TERMINAL_GIT_BRANCH_LIST_TIMEOUT,
    )
    .await
    {
        Ok(output) => output,
        Err(LocalGitProbeError::GitMissing) => return GitBranchListOutcome::GitUnavailable,
        Err(LocalGitProbeError::Timeout) => {
            return GitBranchListOutcome::Error(oxideterm_environment::GitProbeError::new(
                "local git branch list timed out",
            ));
        }
        Err(LocalGitProbeError::Io) => {
            return GitBranchListOutcome::Error(oxideterm_environment::GitProbeError::new(
                "local git branch list failed",
            ));
        }
    };
    let worktrees = run_local_git_command_with_timeout(
        cwd,
        git_worktree_list_args(),
        TERMINAL_GIT_BRANCH_LIST_TIMEOUT,
    )
    .await
    .unwrap_or_else(|_| GitCommandOutput::failure(""));

    interpret_git_branch_list_outputs(branches, worktrees)
}

pub async fn run_local_git_staged_diff(cwd: &str) -> GitStagedDiffOutcome {
    tokio::time::timeout(TERMINAL_GIT_AI_DIFF_TIMEOUT, local_staged_diff(cwd))
        .await
        .unwrap_or_else(|_| {
            GitStagedDiffOutcome::Error(GitProbeError::new("local git staged diff timed out"))
        })
}
async fn local_staged_diff(cwd: &str) -> GitStagedDiffOutcome {
    let root = match run_local_git_command_with_timeout(
        cwd,
        git_repo_root_args(),
        TERMINAL_GIT_AI_DIFF_TIMEOUT,
    )
    .await
    {
        Ok(output) => output,
        Err(LocalGitProbeError::GitMissing) => return GitStagedDiffOutcome::GitUnavailable,
        Err(LocalGitProbeError::Timeout) => {
            return GitStagedDiffOutcome::Error(oxideterm_environment::GitProbeError::new(
                "local git staged diff timed out",
            ));
        }
        Err(LocalGitProbeError::Io) => {
            return GitStagedDiffOutcome::Error(oxideterm_environment::GitProbeError::new(
                "local git staged diff failed",
            ));
        }
    };
    if !root.success {
        return GitStagedDiffOutcome::NotRepository;
    }

    let stat = match run_local_git_command_with_timeout(
        cwd,
        git_staged_diff_stat_args(),
        TERMINAL_GIT_AI_DIFF_TIMEOUT,
    )
    .await
    {
        Ok(output) => output,
        Err(error) => return local_git_staged_diff_error(error),
    };
    let patch = match run_local_git_command_with_timeout(
        cwd,
        git_staged_diff_patch_args(),
        TERMINAL_GIT_AI_DIFF_TIMEOUT,
    )
    .await
    {
        Ok(output) => output,
        Err(error) => return local_git_staged_diff_error(error),
    };

    interpret_git_staged_diff_outputs(stat, patch)
}

fn local_git_staged_diff_error(error: LocalGitProbeError) -> GitStagedDiffOutcome {
    match error {
        LocalGitProbeError::GitMissing => GitStagedDiffOutcome::GitUnavailable,
        LocalGitProbeError::Timeout => GitStagedDiffOutcome::Error(
            oxideterm_environment::GitProbeError::new("local git staged diff timed out"),
        ),
        LocalGitProbeError::Io => GitStagedDiffOutcome::Error(
            oxideterm_environment::GitProbeError::new("local git staged diff failed"),
        ),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LocalGitProbeError {
    GitMissing,
    Timeout,
    Io,
}

async fn run_local_git_command(
    cwd: &str,
    args: oxideterm_environment::GitProbeCommandArgs,
) -> Result<GitCommandOutput, LocalGitProbeError> {
    run_local_git_command_with_timeout(cwd, args, TERMINAL_GIT_PROBE_TIMEOUT).await
}

async fn run_local_git_command_with_timeout(
    cwd: &str,
    args: oxideterm_environment::GitProbeCommandArgs,
    timeout: Duration,
) -> Result<GitCommandOutput, LocalGitProbeError> {
    let mut command = Command::new("git");
    configure_local_git_command(&mut command);
    command
        .kill_on_drop(true)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    // The provider budget is smaller, but sanitization must see a complete
    // document. Reject over-budget output instead of passing a partial secret.
    if args == git_staged_diff_stat_args() || args == git_staged_diff_patch_args() {
        use tokio::io::AsyncReadExt;
        const MAX_DIFF_BYTES: u64 = 1024 * 1024;
        let mut child = command.spawn().map_err(|_| LocalGitProbeError::Io)?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or(LocalGitProbeError::Io)?
            .take(MAX_DIFF_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| LocalGitProbeError::Io)?;
        if bytes.len() as u64 > MAX_DIFF_BYTES {
            return Err(LocalGitProbeError::Io);
        }
        let success = child
            .wait()
            .await
            .map_err(|_| LocalGitProbeError::Io)?
            .success();
        return Ok(GitCommandOutput {
            success,
            stdout: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| LocalGitProbeError::Timeout)?
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                LocalGitProbeError::GitMissing
            } else {
                LocalGitProbeError::Io
            }
        })?;

    Ok(GitCommandOutput {
        success: output.status.success(),
        stdout: String::from_utf8(output.stdout)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()),
    })
}

fn configure_local_git_command(command: &mut Command) {
    #[cfg(windows)]
    {
        // Local Git probes run from the GUI process in the background. Hide the
        // child console so branch/status refreshes do not flash git.exe windows.
        command.creation_flags(TERMINAL_GIT_CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}
