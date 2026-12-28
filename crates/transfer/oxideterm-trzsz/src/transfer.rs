// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use base64::Engine;
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
use base64::engine::general_purpose::STANDARD;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde_json::{Value, json};

use crate::buffer::{DEFAULT_TIMEOUT, MAX_LINE, TrzszBuffer};
use crate::escape::{EscapeCode, escape_chars_to_codes, escaped, unescape_owned};
use crate::types::TRZSZ_PROTOCOL_VERSION;
use crate::{MAX_TRANSFER_CHUNK_SIZE, TextProgressBar, TrzszError};

pub const DEFAULT_MAX_DATA_CHUNK_SIZE: usize = 10 * 1024 * 1024;

// Retain the wire allocation until decoding, without shifting the DATA body.
struct Payload {
    line: String,
    start: usize,
}

impl std::ops::Deref for Payload {
    type Target = str;
    fn deref(&self) -> &str {
        &self.line[self.start..]
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
static STANDARD: std::sync::LazyLock<base64::engine::simd::Simd> = std::sync::LazyLock::new(|| {
    base64::engine::simd::Simd::standard(base64::engine::general_purpose::PAD)
});

pub trait TrzszFileReader: Send {
    fn close_file(&mut self);
    fn path_id(&self) -> u64;
    fn rel_path(&self) -> &[String];
    fn is_dir(&self) -> bool;
    fn size(&self) -> u64;
    fn read_file(&mut self, max_len: usize) -> Result<Vec<u8>, TrzszError>;
}

pub trait TrzszFileWriter: Send {
    fn close_file(&mut self);
    fn file_name(&self) -> &str;
    fn local_name(&self) -> &str;
    fn is_dir(&self) -> bool;
    fn write_file(&mut self, data: &[u8]) -> Result<(), TrzszError>;
    fn delete_file(&mut self) -> Result<String, TrzszError>;
    fn commit_file(&mut self) -> Result<(), TrzszError> {
        Ok(())
    }
    fn finish_file(&mut self) -> Result<(), TrzszError> {
        Ok(())
    }
    fn abort_file(&mut self) -> Result<(), TrzszError> {
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct TrzszSaveParam {
    pub root_path: String,
    pub display_name: String,
}

pub struct TrzszTransfer {
    buffer: TrzszBuffer,
    writer: Box<dyn Fn(Vec<u8>) + Send + Sync>,
    is_windows_shell: bool,
    max_data_chunk_size: usize,
    remote_is_windows: bool,
    timeout: Duration,
    tmux_output_junk: bool,
    transfer_config: Value,
    stopped: bool,
    protocol_newline: &'static str,
    payload_bytes: u64,
    completed_files: u64,
}

#[derive(Clone, Debug)]
pub struct TrzszTransferInput {
    buffer: TrzszBuffer,
}

impl TrzszTransferInput {
    pub fn buffered_bytes(&self) -> usize {
        self.buffer.buffered_bytes()
    }

    pub fn add_received_data(&self, data: &[u8]) {
        self.buffer.add_buffer(data);
    }

    pub(crate) fn push_owned(&self, data: Vec<u8>) {
        self.buffer.push_owned(data);
    }

    pub fn stop_transferring(&self) {
        self.buffer.stop_buffer();
    }
}

impl TrzszTransfer {
    pub fn set_wake_callback(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.buffer.set_wake_callback(wake);
    }

    pub fn new(
        writer: impl Fn(Vec<u8>) + Send + Sync + 'static,
        is_windows_shell: bool,
        max_data_chunk_size: usize,
    ) -> Self {
        Self {
            buffer: TrzszBuffer::default(),
            writer: Box::new(writer),
            is_windows_shell,
            max_data_chunk_size: max_data_chunk_size.clamp(1, MAX_TRANSFER_CHUNK_SIZE),
            remote_is_windows: false,
            timeout: DEFAULT_TIMEOUT,
            tmux_output_junk: false,
            transfer_config: Value::Object(Default::default()),
            stopped: false,
            protocol_newline: "\n",
            payload_bytes: 0,
            completed_files: 0,
        }
    }

    pub fn payload_bytes(&self) -> u64 {
        self.payload_bytes
    }

    pub fn completed_files(&self) -> u64 {
        self.completed_files
    }

    pub fn add_received_data(&mut self, data: &[u8]) {
        if !self.stopped {
            self.buffer.add_buffer(data);
        }
    }

    pub fn input_handle(&self) -> TrzszTransferInput {
        TrzszTransferInput {
            buffer: self.buffer.clone(),
        }
    }

    pub fn stop_transferring(&mut self) {
        self.stopped = true;
        self.buffer.stop_buffer();
    }

    pub fn set_remote_platform(&mut self, remote_is_windows: bool) {
        if remote_is_windows {
            self.remote_is_windows = true;
            self.protocol_newline = "!\n";
        }
    }

    pub fn send_action(
        &mut self,
        confirm: bool,
        remote_is_windows: bool,
    ) -> Result<(), TrzszError> {
        let mut action = json!({
            "lang": "js",
            "confirm": confirm,
            "version": TRZSZ_PROTOCOL_VERSION,
            "support_dir": true,
        });

        if self.is_windows_shell || remote_is_windows {
            action["binary"] = Value::Bool(false);
            action["newline"] = Value::String("!\n".to_string());
        }
        if remote_is_windows {
            self.set_remote_platform(true);
        }

        self.send_string("ACT", &action.to_string())
    }

    pub fn recv_config(&mut self) -> Result<Value, TrzszError> {
        let buffer = self.recv_string("CFG", true)?;
        self.transfer_config = serde_json::from_str(&buffer)
            .map_err(|error| TrzszError::InvalidState(error.to_string()))?;
        // The peer cannot extend an outstanding wait beyond the local handle lifetime.
        self.timeout = self
            .config_u64("timeout")
            .map(|s| Duration::from_secs(s.clamp(1, crate::DEFAULT_HANDLE_TTL.as_secs())))
            .unwrap_or(DEFAULT_TIMEOUT);
        self.tmux_output_junk = self.transfer_config["tmux_output_junk"] == Value::Bool(true);
        Ok(self.transfer_config.clone())
    }

    pub fn client_exit(&mut self, message: &str) -> Result<(), TrzszError> {
        self.send_string("EXIT", message)
    }

    pub fn client_error(&mut self, error: &TrzszError) -> Result<(), TrzszError> {
        // Local filesystem errors can include private paths. Only send stable categories.
        let code = error.code().as_str();
        tracing::warn!(code, "trzsz transfer failed");
        self.stop_transferring();
        self.send_string("FAIL", code)
    }

    pub fn send_files(
        &mut self,
        mut files: Vec<Box<dyn TrzszFileReader>>,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<Vec<String>, TrzszError> {
        let binary = self.config_bool("binary");
        let directory = self.config_bool("directory");
        let max_buffer_size = self
            .config_u64("bufsize")
            .and_then(|value| usize::try_from(value).ok())
            .filter(|&size| size != 0)
            .unwrap_or(self.max_data_chunk_size)
            .min(self.max_data_chunk_size);
        let escape_codes = self.config_escape_codes();

        tracing::info!(
            file_count = files.len(),
            binary,
            directory,
            "starting trzsz upload"
        );
        let mut progress = progress;
        self.send_file_num(files.len(), progress.as_deref_mut())?;

        let mut seen_names = HashSet::new();
        let mut remote_names = Vec::new();
        for file in &mut files {
            let remote_name =
                self.send_file_name(file.as_mut(), directory, progress.as_deref_mut())?;
            if seen_names.insert(remote_name.clone()) {
                remote_names.push(remote_name);
            }

            if file.is_dir() {
                continue;
            }

            let size = file.size();
            self.send_file_size(size, progress.as_deref_mut())?;
            let digest = self.send_file_data(
                file.as_mut(),
                size,
                binary,
                &escape_codes,
                max_buffer_size,
                progress.as_deref_mut(),
            )?;
            file.close_file();
            self.send_file_md5(&digest, progress.as_deref_mut())?;
            self.completed_files = self.completed_files.saturating_add(1);
        }

        tracing::info!(
            completed_files = self.completed_files,
            payload_bytes = self.payload_bytes,
            "completed trzsz upload"
        );
        Ok(remote_names)
    }

    pub fn recv_files(
        &mut self,
        policy: &crate::TrzszTransferPolicy,
        save_param: &TrzszSaveParam,
        mut open_save_file: impl FnMut(
            &TrzszSaveParam,
            &str,
            bool,
            bool,
        ) -> Result<Box<dyn TrzszFileWriter>, TrzszError>,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<Vec<String>, TrzszError> {
        let binary = self.config_bool("binary");
        let directory = self.config_bool("directory");
        let overwrite = self.config_bool("overwrite");
        let escape_codes = self.config_escape_codes();

        let mut progress = progress;
        // In directory mode NUM includes directories. The writer checks the actual file count.
        let num = self.recv_file_num(
            (!directory).then_some(policy.max_file_count),
            progress.as_deref_mut(),
        )?;
        tracing::info!(
            file_count = num,
            binary,
            directory,
            overwrite,
            "starting trzsz download"
        );
        let mut local_names = Vec::new();
        let mut created_files: Vec<Box<dyn TrzszFileWriter>> = Vec::new();

        for _ in 0..num {
            let mut file = self.recv_file_name(
                save_param,
                &mut open_save_file,
                directory,
                overwrite,
                progress.as_deref_mut(),
            )?;

            if !file.is_dir() {
                let size = self.recv_file_size(policy.max_total_bytes, progress.as_deref_mut())?;
                match self.recv_file_data(
                    file.as_mut(),
                    size,
                    binary,
                    &escape_codes,
                    progress.as_deref_mut(),
                ) {
                    Ok(digest) => {
                        file.close_file();
                        self.recv_file_md5(&digest, file.as_mut(), progress.as_deref_mut())?;
                    }
                    Err(error) => {
                        let _ = file.abort_file();
                        return Err(error);
                    }
                }
            }

            created_files.push(file);
        }

        let mut seen_names = HashSet::new();
        for file in &mut created_files {
            file.commit_file()?;
            if seen_names.insert(file.local_name()) {
                local_names.push(file.local_name().to_owned());
            }
            if !file.is_dir() {
                self.completed_files = self.completed_files.saturating_add(1);
            }
        }

        tracing::info!(
            completed_files = self.completed_files,
            payload_bytes = self.payload_bytes,
            "completed trzsz download"
        );
        Ok(local_names)
    }

    fn send_line(&self, kind: &str, buffer: impl AsRef<[u8]>) {
        let bytes = buffer.as_ref();
        let mut line = self.record_prefix(kind, bytes.len());
        line.extend_from_slice(bytes);
        line.extend_from_slice(self.protocol_newline.as_bytes());
        (self.writer)(line);
    }

    fn record_prefix(&self, kind: &str, payload_len: usize) -> Vec<u8> {
        let mut line =
            Vec::with_capacity(kind.len() + 2 + payload_len + self.protocol_newline.len());
        line.push(b'#');
        line.extend_from_slice(kind.as_bytes());
        line.push(b':');
        line
    }

    fn recv_line(
        &self,
        expect_type: &str,
        may_have_junk: bool,
        deadline: Instant,
    ) -> Result<Payload, TrzszError> {
        if self.stopped {
            return Err(TrzszError::InvalidState("Stopped".to_string()));
        }
        let windows = self.is_windows_shell || self.remote_is_windows;
        let mut line = if windows {
            self.buffer.read_windows_until(deadline)?
        } else {
            self.buffer.read_line_until(deadline, MAX_LINE)?
        };
        let tmux = !windows && (self.tmux_output_junk || may_have_junk);
        if tmux {
            while line.ends_with('\r') {
                line.pop();
                let remaining = MAX_LINE.saturating_sub(line.len());
                line.push_str(&self.buffer.read_line_until(deadline, remaining)?);
            }
        }
        let mut start = 0;
        if windows || tmux {
            start = line
                .rfind(&format!("#{expect_type}:"))
                .or_else(|| line.rfind('#'))
                .unwrap_or(0);
        }
        if tmux && let Some(clean) = strip_tmux_status_line(&line[start..]) {
            line = clean;
            start = 0;
        }
        Ok(Payload { line, start })
    }

    fn recv_check(&self, expect_type: &str, may_have_junk: bool) -> Result<Payload, TrzszError> {
        self.recv_check_until(expect_type, may_have_junk, Instant::now() + self.timeout)
    }

    fn recv_check_until(
        &self,
        expect_type: &str,
        may_have_junk: bool,
        deadline: Instant,
    ) -> Result<Payload, TrzszError> {
        let mut line = self.recv_line(expect_type, may_have_junk, deadline)?;
        let Some((kind, _)) = line
            .strip_prefix('#')
            .and_then(|record| record.split_once(':'))
        else {
            return Err(TrzszError::InvalidState(format!(
                "Invalid record while waiting for {expect_type}"
            )));
        };
        if kind != expect_type {
            return Err(TrzszError::InvalidState(format!(
                "Unexpected record while waiting for {expect_type}"
            )));
        }
        line.start += expect_type.len() + 2;
        Ok(line)
    }

    fn send_integer(&self, kind: &str, value: u64) {
        self.send_line(kind, value.to_string());
    }

    fn recv_integer(&self, kind: &str, may_have_junk: bool) -> Result<u64, TrzszError> {
        self.recv_check(kind, may_have_junk)?
            .parse()
            .map_err(|error| TrzszError::InvalidState(format!("Invalid integer: {error}")))
    }

    fn check_integer(&self, expect: u64) -> Result<(), TrzszError> {
        let result = self.recv_integer("SUCC", false)?;
        if result != expect {
            return Err(TrzszError::InvalidState(format!(
                "Integer check [{result}] <> [{expect}]"
            )));
        }
        Ok(())
    }

    fn send_string(&self, kind: &str, value: &str) -> Result<(), TrzszError> {
        self.send_binary(kind, value.as_bytes())
    }

    fn recv_string(&self, kind: &str, may_have_junk: bool) -> Result<String, TrzszError> {
        let decoded = decode_buffer(
            &self.recv_check(kind, may_have_junk)?,
            MAX_TRANSFER_CHUNK_SIZE,
        )?;
        String::from_utf8(decoded).map_err(|error| TrzszError::InvalidState(error.to_string()))
    }

    fn send_binary(&self, kind: &str, buffer: &[u8]) -> Result<(), TrzszError> {
        let compressed = compress_buffer(buffer)?;
        let len = base64::encoded_len(compressed.len(), true)
            .ok_or_else(|| TrzszError::InvalidState("Encoded record too large".into()))?;
        let mut wire = self.record_prefix(kind, len);
        let start = wire.len();
        wire.resize(start + len, 0);
        STANDARD
            .encode_slice(compressed, &mut wire[start..])
            .map_err(|_| TrzszError::InvalidState("Encoded record too large".into()))?;
        wire.extend_from_slice(self.protocol_newline.as_bytes());
        (self.writer)(wire);
        Ok(())
    }

    fn recv_binary(&self, kind: &str, may_have_junk: bool) -> Result<Vec<u8>, TrzszError> {
        decode_buffer(&self.recv_check(kind, may_have_junk)?, 16)
    }

    fn check_binary(&self, expect: &[u8]) -> Result<(), TrzszError> {
        let result = self.recv_binary("SUCC", false)?;
        if result != expect {
            return Err(TrzszError::InvalidState("Binary check failed".to_string()));
        }
        Ok(())
    }

    fn send_data(
        &self,
        data: Vec<u8>,
        binary: bool,
        escape_codes: &[EscapeCode],
    ) -> Result<(), TrzszError> {
        if !binary {
            return self.send_binary("DATA", &data);
        }

        let escaped = escaped(&data, escape_codes).unwrap_or(data);
        self.send_line("DATA", escaped.len().to_string());
        (self.writer)(escaped);
        Ok(())
    }

    fn recv_data(
        &self,
        binary: bool,
        escape_codes: &[EscapeCode],
        remaining: u64,
    ) -> Result<Vec<u8>, TrzszError> {
        let deadline = Instant::now() + self.timeout;
        let limit = remaining.min(self.max_data_chunk_size as u64) as usize;
        let record = self.recv_check_until("DATA", false, deadline)?;
        let data = if binary {
            let size = record
                .parse::<usize>()
                .map_err(|_| TrzszError::InvalidState("Invalid DATA length".into()))?;
            let wire_limit = if escape_codes.is_empty() {
                limit
            } else {
                limit * 2
            };
            if size > wire_limit {
                return Err(TrzszError::ChunkTooLarge {
                    requested: size,
                    max: wire_limit,
                });
            }
            unescape_owned(self.buffer.read_binary_until(size, deadline)?, escape_codes)
        } else {
            decode_buffer(&record, limit)?
        };
        if data.is_empty() {
            return Err(TrzszError::InvalidState("Empty DATA block".into()));
        }
        if data.len() > limit {
            return Err(TrzszError::ChunkTooLarge {
                requested: data.len(),
                max: limit,
            });
        }
        Ok(data)
    }

    fn send_file_num(
        &self,
        num: usize,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<(), TrzszError> {
        self.send_integer("NUM", num as u64);
        self.check_integer(num as u64)?;
        if let Some(progress) = progress {
            progress.on_num(num);
        }
        Ok(())
    }

    fn send_file_name(
        &self,
        file: &mut dyn TrzszFileReader,
        directory: bool,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<String, TrzszError> {
        let rel_path = file.rel_path();
        let file_name = rel_path
            .last()
            .ok_or_else(|| TrzszError::InvalidPath("empty trzsz rel path".to_string()))?;
        if directory {
            self.send_string(
                "NAME",
                &json!({
                    "path_id": file.path_id(),
                    "path_name": rel_path,
                    "is_dir": file.is_dir(),
                })
                .to_string(),
            )?;
        } else {
            self.send_string("NAME", file_name)?;
        }

        let remote_name = self.recv_string("SUCC", false)?;
        if let Some(progress) = progress {
            progress.on_name(file_name);
        }
        Ok(remote_name)
    }

    fn send_file_size(
        &self,
        size: u64,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<(), TrzszError> {
        self.send_integer("SIZE", size);
        self.check_integer(size)?;
        if let Some(progress) = progress {
            progress.on_size(size);
        }
        Ok(())
    }

    fn send_file_data(
        &mut self,
        file: &mut dyn TrzszFileReader,
        size: u64,
        binary: bool,
        escape_codes: &[EscapeCode],
        max_buffer_size: usize,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<[u8; 16], TrzszError> {
        let mut progress = progress;
        let mut step = 0;
        if let Some(progress) = progress.as_deref_mut() {
            progress.on_step(step);
        }

        let mut buffer_size = 1024.min(max_buffer_size);
        let mut context = md5::Context::new();
        while step < size {
            let begin_time = Instant::now();
            let request = (size - step).min(buffer_size as u64) as usize;
            let data = file.read_file(request)?;
            if data.len() > request {
                return Err(TrzszError::ChunkTooLarge {
                    requested: data.len(),
                    max: request,
                });
            }
            if data.is_empty() {
                return Err(TrzszError::InvalidState(format!(
                    "Unexpected EOF while reading {}",
                    file.rel_path().join("/")
                )));
            }
            let len = data.len();
            context.consume(&data);
            self.send_data(data, binary, escape_codes)?;
            self.check_integer(len as u64)?;
            step += len as u64;
            self.payload_bytes = self.payload_bytes.saturating_add(len as u64);
            if let Some(progress) = progress.as_deref_mut() {
                progress.on_step(step);
            }

            let chunk_time = begin_time.elapsed();
            if len == buffer_size
                && chunk_time < Duration::from_millis(500)
                && buffer_size < max_buffer_size
            {
                buffer_size = (buffer_size * 2).min(max_buffer_size);
            } else if chunk_time >= Duration::from_millis(2000) && buffer_size > 1024 {
                buffer_size = 1024;
            }
        }

        Ok(context.finalize().0)
    }

    fn send_file_md5(
        &self,
        digest: &[u8; 16],
        progress: Option<&mut TextProgressBar>,
    ) -> Result<(), TrzszError> {
        self.send_binary("MD5", digest)?;
        self.check_binary(digest)?;
        if let Some(progress) = progress {
            progress.on_done();
        }
        Ok(())
    }

    fn recv_file_num(
        &self,
        limit: Option<usize>,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<usize, TrzszError> {
        let num = usize::try_from(self.recv_integer("NUM", false)?)
            .map_err(|_| TrzszError::InvalidState("Invalid file count".into()))?;
        if let Some(max) = limit
            && num > max
        {
            return Err(TrzszError::MaxFileCountExceeded { selected: num, max });
        }
        self.send_integer("SUCC", num as u64);
        if let Some(progress) = progress {
            progress.on_num(num);
        }
        Ok(num)
    }

    fn recv_file_name(
        &self,
        save_param: &TrzszSaveParam,
        open_save_file: &mut impl FnMut(
            &TrzszSaveParam,
            &str,
            bool,
            bool,
        ) -> Result<Box<dyn TrzszFileWriter>, TrzszError>,
        directory: bool,
        overwrite: bool,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<Box<dyn TrzszFileWriter>, TrzszError> {
        let file_name = self.recv_string("NAME", false)?;
        let file = open_save_file(save_param, &file_name, directory, overwrite)?;
        self.send_string("SUCC", file.local_name())?;
        if let Some(progress) = progress {
            progress.on_name(file.file_name());
        }
        Ok(file)
    }

    fn recv_file_size(
        &self,
        max: u64,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<u64, TrzszError> {
        let size = self.recv_integer("SIZE", false)?;
        if size > max.saturating_sub(self.payload_bytes) {
            return Err(TrzszError::MaxTotalBytesExceeded {
                selected: self.payload_bytes.saturating_add(size),
                max,
            });
        }
        self.send_integer("SUCC", size);
        if let Some(progress) = progress {
            progress.on_size(size);
        }
        Ok(size)
    }

    fn recv_file_data(
        &mut self,
        file: &mut dyn TrzszFileWriter,
        size: u64,
        binary: bool,
        escape_codes: &[EscapeCode],
        progress: Option<&mut TextProgressBar>,
    ) -> Result<[u8; 16], TrzszError> {
        let mut progress = progress;
        let mut step = 0;
        if let Some(progress) = progress.as_deref_mut() {
            progress.on_step(step);
        }
        let mut context = md5::Context::new();
        while step < size {
            let data = self.recv_data(binary, escape_codes, size - step)?;
            file.write_file(&data)?;
            step += data.len() as u64;
            self.payload_bytes = self.payload_bytes.saturating_add(data.len() as u64);
            if let Some(progress) = progress.as_deref_mut() {
                progress.on_step(step);
            }
            self.send_integer("SUCC", data.len() as u64);
            context.consume(&data);
        }
        Ok(context.finalize().0)
    }

    fn recv_file_md5(
        &self,
        digest: &[u8; 16],
        file: &mut dyn TrzszFileWriter,
        progress: Option<&mut TextProgressBar>,
    ) -> Result<(), TrzszError> {
        let expected_digest = self.recv_binary("MD5", false)?;
        if digest != expected_digest.as_slice() {
            return Err(TrzszError::InvalidState("Check MD5 failed".to_string()));
        }

        // A positive final acknowledgement also promises that local commit succeeded.
        file.finish_file()?;
        self.send_binary("SUCC", digest)?;
        if let Some(progress) = progress {
            progress.on_done();
        }
        Ok(())
    }

    fn config_bool(&self, key: &str) -> bool {
        self.transfer_config[key] == Value::Bool(true)
    }

    fn config_u64(&self, key: &str) -> Option<u64> {
        self.transfer_config[key].as_u64()
    }

    fn config_escape_codes(&self) -> Vec<EscapeCode> {
        let Some(values) = self.transfer_config["escape_chars"].as_array() else {
            return Vec::new();
        };
        let escape_chars: Vec<Vec<String>> = values
            .iter()
            .filter_map(|value| {
                value.as_array().map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
            })
            .collect();
        escape_chars_to_codes(&escape_chars)
    }
}

fn compress_buffer(buffer: &[u8]) -> Result<Vec<u8>, TrzszError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(buffer)?;
    Ok(encoder.finish()?)
}

#[cfg(test)]
fn encode_buffer(buffer: &[u8]) -> Result<String, TrzszError> {
    Ok(STANDARD.encode(compress_buffer(buffer)?))
}

#[cfg(test)]
pub mod tests_support {
    pub fn encode_buffer_for_tests(buffer: &[u8]) -> String {
        super::encode_buffer(buffer).expect("encode trzsz fixture")
    }
}

fn decode_buffer(buffer: &str, limit: usize) -> Result<Vec<u8>, TrzszError> {
    let bytes = STANDARD
        .decode(buffer)
        .map_err(|error| TrzszError::InvalidState(error.to_string()))?;
    let decoder = ZlibDecoder::new(bytes.as_slice());
    let mut output = Vec::new();
    decoder.take(limit as u64 + 1).read_to_end(&mut output)?;
    if output.len() > limit {
        return Err(TrzszError::ChunkTooLarge {
            requested: output.len(),
            max: limit,
        });
    }
    Ok(output)
}

fn strip_tmux_status_line(line: &str) -> Option<String> {
    const START: &str = "\x1bP=";
    const END: &str = "\x1b\\";
    let (prefix, mut tail) = line.split_once(START)?;
    let mut output = String::from(prefix);
    // Skip each complete status once, dropping an incomplete suffix as before.
    while let Some((_, rest)) = tail
        .split_once(START)
        .and_then(|(_, rest)| rest.split_once(END))
    {
        if let Some((prefix, next)) = rest.split_once(START) {
            output.push_str(prefix);
            tail = next;
        } else {
            output.push_str(rest);
            break;
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Debug)]
    struct MemoryReader {
        rel_path: Vec<String>,
        data: Vec<u8>,
        offset: usize,
    }

    impl TrzszFileReader for MemoryReader {
        fn close_file(&mut self) {}
        fn path_id(&self) -> u64 {
            1
        }
        fn rel_path(&self) -> &[String] {
            &self.rel_path
        }
        fn is_dir(&self) -> bool {
            false
        }
        fn size(&self) -> u64 {
            self.data.len() as u64
        }
        fn read_file(&mut self, max_len: usize) -> Result<Vec<u8>, TrzszError> {
            let end = (self.offset + max_len).min(self.data.len());
            let data = self.data[self.offset..end].to_vec();
            self.offset = end;
            Ok(data)
        }
    }

    #[test]
    fn sends_action_and_receives_config() {
        let output = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let output_clone = output.clone();
        let mut transfer = TrzszTransfer::new(
            move |data| output_clone.lock().unwrap().push(data),
            false,
            DEFAULT_MAX_DATA_CHUNK_SIZE,
        );
        transfer.send_action(true, false).unwrap();
        let action_line = String::from_utf8(output.lock().unwrap()[0].clone()).unwrap();
        assert!(action_line.starts_with("#ACT:"));
        assert!(action_line.ends_with('\n'));

        let config = json!({"binary": false, "directory": false});
        let encoded = encode_buffer(config.to_string().as_bytes()).unwrap();
        transfer.add_received_data(format!("#CFG:{encoded}\n").as_bytes());
        assert_eq!(transfer.recv_config().unwrap(), config);

        // Independently encoded zlib/standard Base64, with terminal noise before the record.
        transfer.tmux_output_junk = true;
        transfer.add_received_data(b"noise#DATA:eJzLSM3JyQcABiwCFQ==\n");
        assert_eq!(transfer.recv_data(false, &[], 5).unwrap(), b"hello");
        transfer.set_remote_platform(true);
        transfer.add_received_data(b"#DATA:eJzLSM3JyQcABiwCFQ==!\n");
        assert_eq!(transfer.recv_data(false, &[], 5).unwrap(), b"hello");
        transfer.send_binary("DATA", b"hello").unwrap();
        let writes = output.lock().unwrap();
        let payload = writes
            .last()
            .unwrap()
            .strip_prefix(b"#DATA:")
            .unwrap()
            .strip_suffix(b"!\n")
            .unwrap();
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .unwrap();
        let mut text = String::new();
        ZlibDecoder::new(compressed.as_slice())
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "hello");
    }

    #[test]
    fn rejects_invalid_records_without_echoing_private_input() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let out = writes.clone();
        let mut transfer =
            TrzszTransfer::new(move |bytes| out.lock().unwrap().push(bytes), false, 1024);
        transfer.add_received_data("错:private-input\n#OTHER:private-input\n".as_bytes());
        for _ in 0..2 {
            let error = transfer
                .recv_check("DATA", false)
                .err()
                .expect("invalid record");
            assert!(!error.to_string().contains("private-input"));
        }
        transfer
            .client_error(&TrzszError::InvalidPath("private-path".into()))
            .unwrap();
        let sent = writes.lock().unwrap();
        let fail = std::str::from_utf8(&sent[0])
            .unwrap()
            .trim()
            .strip_prefix("#FAIL:")
            .unwrap();
        assert_eq!(decode_buffer(fail, 128).unwrap(), b"invalid_path");
    }

    #[test]
    fn limits_data_on_wire_and_after_decoding_before_ack() {
        let mut transfer =
            TrzszTransfer::new(|_| panic!("unexpected acknowledgement"), false, 1024);
        transfer.add_received_data(b"#NUM:3\n#SIZE:8\n");
        assert!(matches!(
            transfer.recv_file_num(Some(2), None),
            Err(TrzszError::MaxFileCountExceeded {
                selected: 3,
                max: 2
            })
        ));
        assert!(matches!(
            transfer.recv_file_size(7, None),
            Err(TrzszError::MaxTotalBytesExceeded {
                selected: 8,
                max: 7
            })
        ));
        transfer.add_received_data(b"#DATA:999999999\n#DATA:0\n#DATA:4\n!x!x#DATA:3\nabc");
        assert!(matches!(
            transfer.recv_data(true, &[], 10),
            Err(TrzszError::ChunkTooLarge { max: 10, .. })
        ));
        assert!(matches!(
            transfer.recv_data(true, &[], 10),
            Err(TrzszError::InvalidState(_))
        ));
        let escapes = [[b'a', b'!', b'x']];
        assert_eq!(transfer.recv_data(true, &escapes, 2).unwrap(), b"aa");
        assert!(matches!(
            transfer.recv_data(true, &escapes, 2),
            Err(TrzszError::ChunkTooLarge { max: 2, .. })
        ));
        transfer.add_received_data(b"#DATA:eJzLSy1XSMssyi1PLEoFAB51BMg=\n");
        assert!(matches!(
            transfer.recv_data(false, &[], 3),
            Err(TrzszError::ChunkTooLarge { max: 3, .. })
        ));
    }

    #[test]
    fn binary_transfer_preserves_plain_spans_and_unknown_escape_pairs() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let sent = output.clone();
        let mut transfer =
            TrzszTransfer::new(move |bytes| sent.lock().unwrap().push(bytes), false, 1024);
        for codes in [
            &[[b'a', b'!', b'x'], [b'b', b'!', b'y']][..],
            &[
                [b'a', b'!', b'x'],
                [b'b', b'!', b'y'],
                [b'c', b'?', b'z'],
                [b'a', b'?', b'w'],
            ],
        ] {
            let plain = b"0123456789012345678901234567890ab--a";
            let wire = b"0123456789012345678901234567890!x!y--!x";
            transfer.send_data(plain.to_vec(), true, codes).unwrap();
            assert_eq!(output.lock().unwrap().pop().unwrap(), wire);
            transfer.add_received_data(b"#DATA:10\n!!x!y!q!x!");
            assert_eq!(transfer.recv_data(true, codes, 10).unwrap(), b"!ab!qa!");
        }
    }

    #[test]
    fn send_files_writes_protocol_and_reads_success_acks() {
        let output = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let output_clone = output.clone();
        let mut transfer = TrzszTransfer::new(
            move |data| output_clone.lock().unwrap().push(data),
            false,
            DEFAULT_MAX_DATA_CHUNK_SIZE,
        );
        transfer.transfer_config = json!({"binary": false, "directory": false});
        let remote_name = encode_buffer(b"remote.txt").unwrap();
        let digest = md5::compute(b"hello").0;
        transfer.add_received_data(format!("#SUCC:1\n#SUCC:{remote_name}\n#SUCC:5\n").as_bytes());
        transfer.add_received_data(b"#SUCC:5\n");
        transfer
            .add_received_data(format!("#SUCC:{}\n", encode_buffer(&digest).unwrap()).as_bytes());

        let names = transfer
            .send_files(
                vec![Box::new(MemoryReader {
                    rel_path: vec!["hello.txt".to_string()],
                    data: b"hello".to_vec(),
                    offset: 0,
                })],
                None,
            )
            .unwrap();
        assert_eq!(names, vec!["remote.txt"]);
        assert_eq!(transfer.payload_bytes(), 5);
        assert_eq!(transfer.completed_files(), 1);
        let writes = output.lock().unwrap();
        assert!(
            String::from_utf8(writes[0].clone())
                .unwrap()
                .starts_with("#NUM:1")
        );
        assert!(
            String::from_utf8(writes[1].clone())
                .unwrap()
                .starts_with("#NAME:")
        );
        assert!(
            String::from_utf8(writes[2].clone())
                .unwrap()
                .starts_with("#SIZE:5")
        );
        assert!(
            String::from_utf8(writes[3].clone())
                .unwrap()
                .starts_with("#DATA:")
        );
        assert!(
            String::from_utf8(writes[4].clone())
                .unwrap()
                .starts_with("#MD5:")
        );
    }
}
