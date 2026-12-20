// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use ::windows::Win32::{
    Foundation::HANDLE,
    System::{JobObjects::*, Threading::CREATE_NO_WINDOW},
};
use rand::{Rng, rngs::OsRng};
use std::{
    net::{Ipv4Addr, TcpListener},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) struct Server {
    child: Child,
    _job: OwnedHandle,
    _directory: tempfile::TempDir,
    pub display: X11Display,
    pub cookie: X11AuthCookie,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn attach_job(child: &Child) -> ::windows::core::Result<OwnedHandle> {
    // The kernel also retires the server if the host crashes. The child handle
    // is borrowed, while OwnedHandle receives the sole new job handle.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let owner = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as _,
            std::mem::size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
        Ok(owner)
    }
}

fn unavailable(_: std::io::Error) -> X11ForwardingError {
    X11ForwardingError::MissingDisplay
}

impl Server {
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn start(executable: &Path, kind: WindowsX11ServerKind) -> X11Result<Self> {
        // Windows may allocate consecutive ephemeral ports below the X11
        // base. Reserve a valid display directly, leaving :0 for external servers.
        let (listener, number) = (0..8)
            .find_map(|_| {
                let number = OsRng.gen_range(1..=u16::MAX - X11Display::TCP_PORT_BASE);
                let port = X11Display::TCP_PORT_BASE + number;
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?;
                Some((listener, number))
            })
            .ok_or(X11ForwardingError::MissingDisplay)?;
        let display = windows_display(&format!(":{number}"))?;
        let port = display.tcp_port()?;
        let directory = tempfile::Builder::new()
            .prefix("oxideterm-x11-")
            .tempdir()
            .map_err(unavailable)?;
        let path = directory.path().join("authority");
        let cookie = X11AuthCookie::random();
        // Only the private bootstrap file contains the server cookie. Never put
        // it on the command line or in the inherited environment.
        let mut record = Zeroizing::new(Vec::with_capacity(64));
        record.extend_from_slice(&crate::X11AuthorityFamily::Wild.code().to_be_bytes());
        for field in [
            &[][..],
            number.to_string().as_bytes(),
            b"MIT-MAGIC-COOKIE-1",
            cookie.as_bytes(),
        ] {
            record.extend_from_slice(&(field.len() as u16).to_be_bytes());
            record.extend_from_slice(field);
        }
        std::fs::write(&path, &*record).map_err(unavailable)?;
        drop(record);
        drop(listener);
        let mut command = Command::new(executable);
        command
            .current_dir(directory.path())
            .env("HOME", directory.path())
            .env("XAUTHORITY", &path)
            .env_remove("DISPLAY")
            .arg(format!(":{number}"))
            .args(["-multiwindow", "-noreset", "-noclipboard"]);
        // VcXsrv needs explicit `-listen tcp`; Xming 6.9 listens on TCP by default
        // and rejects the newer `-listen` option.
        if kind == WindowsX11ServerKind::VcXsrv {
            command.args(["-listen", "tcp"]);
        }
        let mut child = command
            .args(["-nolisten", "inet6", "-auth"])
            .arg(&path)
            .arg("-logfile")
            .arg(directory.path().join("server.log"))
            .arg("-silent-dup-error")
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| X11ForwardingError::LocalServerNotInstalled)?;
        let job = attach_job(&child).map_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
            X11ForwardingError::MissingDisplay
        })?;
        let mut server = Self {
            child,
            _job: job,
            _directory: directory,
            display,
            cookie,
        };
        timeout(AUTH_TIMEOUT, async {
            while server.running() {
                if let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
                    // Fail closed if VcXsrv could not load -auth, including paths
                    // unsupported by a particular build of the X server.
                    stream
                        .write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])
                        .await
                        .map_err(unavailable)?;
                    if stream.read_u8().await.map_err(unavailable)? != 0 {
                        return Err(X11ForwardingError::MissingAuthEntry);
                    }
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(X11ForwardingError::MissingDisplay)
        })
        .await
        .map_err(|_| X11ForwardingError::MissingDisplay)??;
        // The server retains the authorization for its non-resetting lifetime.
        std::fs::remove_file(path).map_err(unavailable)?;
        Ok(server)
    }
}
