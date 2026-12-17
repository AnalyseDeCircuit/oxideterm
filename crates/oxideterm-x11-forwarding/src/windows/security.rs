// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native Windows X servers often authorize the local host without installing
//! xauth. Ask the server for a real per-client authorization over X11 SECURITY.

use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MIT: &[u8] = b"MIT-MAGIC-COOKIE-1";
const COOKIE_LEN: usize = 16;
const QUERY_EXTENSION: u8 = 98;
const SECURITY_GENERATE: u8 = 1;
const TIMEOUT_AND_TRUST: u32 = 3;

fn failed(_: std::io::Error) -> X11ForwardingError {
    X11ForwardingError::MissingAuthEntry
}

async fn reply(stream: &mut TcpStream, sequence: u16, words: u32) -> X11Result<[u8; 32]> {
    let mut bytes = [0; 32];
    stream.read_exact(&mut bytes).await.map_err(failed)?;
    if bytes[0] != 1 || bytes[2..4] != sequence.to_le_bytes() || bytes[4..8] != words.to_le_bytes()
    {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    Ok(bytes)
}

pub(super) async fn authorize(
    mut stream: TcpStream,
    cookie: Option<X11AuthCookie>,
    policy: X11ForwardPolicy,
) -> X11Result<X11AuthCookie> {
    // The setup header and all subsequent requests use little-endian X11 v11.
    let mut setup = Zeroizing::new(Vec::with_capacity(48));
    setup.extend_from_slice(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    if let Some(auth) = &cookie {
        if auth.len() != COOKIE_LEN {
            return Err(X11ForwardingError::MissingAuthEntry);
        }
        setup[6] = MIT.len() as u8;
        setup[8] = COOKIE_LEN as u8;
        setup.extend_from_slice(MIT);
        setup.extend_from_slice(&[0, 0]);
        setup.extend_from_slice(auth.as_bytes());
    }
    stream.write_all(&setup).await.map_err(failed)?;
    drop(setup);
    let mut header = [0; 8];
    stream.read_exact(&mut header).await.map_err(failed)?;
    if header[0] != 1 || header[2..4] != 11u16.to_le_bytes() {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    let length = u16::from_le_bytes([header[6], header[7]]) as usize * 4;
    if length < 32 {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    let mut info = vec![0; length];
    stream.read_exact(&mut info).await.map_err(failed)?;
    if policy.is_trusted()
        && let Some(auth) = cookie
    {
        return Ok(auth);
    }

    // QueryExtension and QueryVersion must succeed before requesting either
    // trust level. Never substitute a trusted cookie for an untrusted request.
    stream
        .write_all(&[QUERY_EXTENSION, 0, 4, 0, 8, 0, 0, 0])
        .await
        .map_err(failed)?;
    stream.write_all(b"SECURITY").await.map_err(failed)?;
    let extension = reply(&mut stream, 1, 0).await?;
    if extension[8] != 1 || extension[9] < 128 {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    let opcode = extension[9];
    stream
        .write_all(&[opcode, 0, 2, 0, 1, 0, 0, 0])
        .await
        .map_err(failed)?;
    if reply(&mut stream, 2, 0).await?[8..10] != 1u16.to_le_bytes() {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    let expiry = crate::prepare::xauth_expiry_seconds(policy.timeout_millis).unwrap_or(0) as u32;
    let mut request = vec![opcode, SECURITY_GENERATE, 10, 0, MIT.len() as u8, 0, 0, 0];
    request.extend_from_slice(&TIMEOUT_AND_TRUST.to_le_bytes());
    request.extend_from_slice(MIT);
    request.extend_from_slice(&[0, 0]);
    request.extend_from_slice(&expiry.to_le_bytes());
    request.extend_from_slice(&u32::from(!policy.is_trusted()).to_le_bytes());
    stream.write_all(&request).await.map_err(failed)?;
    let authorization = reply(&mut stream, 3, (COOKIE_LEN / 4) as u32).await?;
    if authorization[12..14] != (COOKIE_LEN as u16).to_le_bytes() {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    let mut generated = Zeroizing::new(vec![0; COOKIE_LEN]);
    stream.read_exact(&mut generated).await.map_err(failed)?;
    X11AuthCookie::from_bytes(std::mem::take(&mut *generated))
}
