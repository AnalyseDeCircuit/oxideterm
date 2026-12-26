// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
};

pub(super) struct RunningCommand {
    child: Child,
    succeeded: bool,
}

fn default_shell_path() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/bash"
            }
            .into()
        })
}

fn shell(command: &str) -> Command {
    let mut shell = Command::new(default_shell_path());
    shell
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    shell
}

struct ProcessGroup(libc::pid_t);

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if self.0 > 0 {
            // Only target the group created before exec for this command.
            let _ = unsafe { libc::kill(-self.0, libc::SIGKILL) };
        }
    }
}

pub(super) async fn run(command: &str) -> io::Result<i32> {
    let mut child = tokio::process::Command::from(shell(command))
        .kill_on_drop(true)
        .spawn()?;
    let mut group = ProcessGroup(
        child
            .id()
            .ok_or_else(|| io::Error::other("missing child pid"))? as libc::pid_t,
    );
    let status = child.wait().await?;
    if status.success() {
        group.0 = 0;
    }
    Ok(status.code().unwrap_or(-1))
}

impl RunningCommand {
    pub(super) fn spawn(command: &str) -> io::Result<Self> {
        let child = shell(command).spawn()?;
        Ok(Self {
            child,
            succeeded: false,
        })
    }

    pub(super) fn try_wait(&mut self) -> io::Result<Option<i32>> {
        Ok(self.child.try_wait()?.map(|status| {
            self.succeeded = status.success();
            status.code().unwrap_or(-1)
        }))
    }
}

impl Drop for RunningCommand {
    fn drop(&mut self) {
        if !self.succeeded {
            drop(ProcessGroup(self.child.id() as libc::pid_t));
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
