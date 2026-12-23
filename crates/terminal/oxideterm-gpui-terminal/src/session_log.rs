use oxideterm_terminal_engine::stream::PrintableTextFilter;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use chrono::{DateTime, Local};
use oxideterm_settings::{
    ParsedTerminalSessionLogDirectoryTemplate, ParsedTerminalSessionLogTemplate,
    TerminalSessionLogFileMode, TerminalSessionLogSizeLimitPolicy, TerminalSessionLogTemplatePart,
    TerminalSessionLogTemplateVariable, parse_terminal_session_log_content_template,
    parse_terminal_session_log_directory_template, parse_terminal_session_log_file_name_template,
};

const SESSION_LOG_QUEUE_CAPACITY: usize = 256;
const SESSION_LOG_CHUNK_BYTES: usize = 64 * 1024;
const SESSION_LOG_FLUSH_INTERVAL: Duration = Duration::from_millis(500);
const MAX_ROTATED_LOG_PARTS: usize = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalSessionLogState {
    Idle,
    Logging,
    Paused,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalSessionLogStatus {
    pub state: TerminalSessionLogState,
    pub path: Option<PathBuf>,
    pub bytes_written: u64,
    pub failed: bool,
}

impl Default for TerminalSessionLogStatus {
    fn default() -> Self {
        Self {
            state: TerminalSessionLogState::Idle,
            path: None,
            bytes_written: 0,
            failed: false,
        }
    }
}

#[derive(Clone)]
pub struct TerminalSessionLogOptions {
    pub directory: PathBuf,
    pub directory_template: String,
    pub include_control_sequences: bool,
    pub retention_days: u64,
    pub allow_retention_cleanup: bool,
    pub max_file_bytes: Option<u64>,
    pub size_limit_policy: TerminalSessionLogSizeLimitPolicy,
    pub file_name_template: String,
    pub content_template: String,
    pub file_mode: TerminalSessionLogFileMode,
    pub context: TerminalSessionLogContext,
}

#[derive(Clone, Default)]
pub struct TerminalSessionLogContext {
    pub session: String,
    pub host: String,
    pub username: String,
    pub protocol: String,
}

enum SessionLogCommand {
    Output(Vec<u8>),
    Printable(Vec<u8>),
    Flush(SyncSender<bool>),
    Finish,
}

pub struct TerminalSessionLog {
    include_control_sequences: bool,
    state: TerminalSessionLogState,
    active_path: Arc<Mutex<PathBuf>>,
    sender: Option<SyncSender<SessionLogCommand>>,
    worker: Option<JoinHandle<io::Result<()>>>,
    cancelled: Arc<AtomicBool>,
    bytes_written: Arc<AtomicU64>,
    failure: Arc<Mutex<Option<String>>>,
}

pub fn prune_terminal_session_logs(directory: &Path, retention_days: u64) -> io::Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    remove_expired_logs(directory, retention_days)
}

impl TerminalSessionLog {
    pub fn start(options: TerminalSessionLogOptions) -> io::Result<Self> {
        fs::create_dir_all(&options.directory)?;
        if options.allow_retention_cleanup {
            remove_expired_logs(&options.directory, options.retention_days)?;
        }
        let directory_template =
            parse_terminal_session_log_directory_template(&options.directory_template)
                .map_err(|_| io::Error::other("invalid terminal session log directory template"))?;
        let file_name_template =
            parse_terminal_session_log_file_name_template(&options.file_name_template)
                .map_err(|_| io::Error::other("invalid terminal session log file name template"))?;
        let content_template =
            parse_terminal_session_log_content_template(&options.content_template)
                .map_err(|_| io::Error::other("invalid terminal session log content template"))?;
        let session_directory = create_session_log_directory(
            &options.directory,
            &directory_template,
            &options.context,
        )?;
        let (mut path, mut file, mut initial_bytes) = create_log_file(
            &session_directory,
            &file_name_template,
            &options.context,
            options.file_mode,
        )?;
        let base_file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("session.log")
            .to_string();
        let mut next_part_index = 2usize;
        if options
            .max_file_bytes
            .is_some_and(|max_file_bytes| initial_bytes >= max_file_bytes)
        {
            match options.size_limit_policy {
                TerminalSessionLogSizeLimitPolicy::Stop => {
                    return Err(io::Error::other(
                        "terminal session log already reached its size limit",
                    ));
                }
                TerminalSessionLogSizeLimitPolicy::Rotate => {
                    (path, file) = open_next_rotated_log_file(
                        &session_directory,
                        &base_file_name,
                        &mut next_part_index,
                    )?;
                    initial_bytes = 0;
                }
            }
        }
        let (sender, receiver) = mpsc::sync_channel(SESSION_LOG_QUEUE_CAPACITY);
        let cancelled = Arc::new(AtomicBool::new(false));
        let bytes_written = Arc::new(AtomicU64::new(initial_bytes));
        let active_path = Arc::new(Mutex::new(path));
        let failure = Arc::new(Mutex::new(None));
        let worker_cancelled = cancelled.clone();
        let worker_bytes_written = bytes_written.clone();
        let worker_failure = failure.clone();
        let rotation = LogRotationState {
            policy: options.size_limit_policy,
            directory: session_directory,
            base_file_name,
            next_part_index,
            active_path: active_path.clone(),
        };
        let worker = thread::Builder::new()
            .name("terminal-session-log".to_string())
            .spawn(move || {
                let result = run_session_log_writer(
                    file,
                    initial_bytes,
                    receiver,
                    worker_cancelled,
                    worker_bytes_written,
                    options.include_control_sequences,
                    options.max_file_bytes,
                    rotation,
                    content_template,
                    options.context,
                );
                if let Err(error) = &result
                    && let Ok(mut failure) = worker_failure.lock()
                {
                    // The pane reports only a generic failure; terminal contents never enter errors.
                    *failure = Some(error.to_string());
                }
                result
            })?;

        Ok(Self {
            state: TerminalSessionLogState::Logging,
            include_control_sequences: options.include_control_sequences,
            active_path,
            sender: Some(sender),
            worker: Some(worker),
            cancelled,
            bytes_written,
            failure,
        })
    }

    pub fn status(&self) -> TerminalSessionLogStatus {
        let failed = self.failure.lock().is_ok_and(|failure| failure.is_some());
        let path = self.active_path.lock().ok().map(|path| path.clone());
        TerminalSessionLogStatus {
            state: if failed {
                TerminalSessionLogState::Idle
            } else {
                self.state
            },
            path,
            bytes_written: self.bytes_written.load(Ordering::Relaxed),
            failed,
        }
    }

    pub fn pause(&mut self) -> io::Result<()> {
        if self.state != TerminalSessionLogState::Logging {
            return Ok(());
        }
        self.flush()?;
        self.state = TerminalSessionLogState::Paused;
        Ok(())
    }

    pub fn resume(&mut self) {
        if self.state == TerminalSessionLogState::Paused {
            self.state = TerminalSessionLogState::Logging;
        }
    }

    pub fn flush(&self) -> io::Result<()> {
        let (acknowledge, acknowledgement) = mpsc::sync_channel(0);
        self.send(SessionLogCommand::Flush(acknowledge))?;
        match acknowledgement.recv() {
            Ok(true) => Ok(()),
            _ => Err(io::Error::other(
                "terminal session log could not be flushed",
            )),
        }
    }

    pub(crate) fn include_control_sequences(&self) -> bool {
        self.include_control_sequences
    }

    /// Standalone raw input still uses the incremental filter when requested.
    pub fn write_output(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        self.enqueue(bytes, SessionLogCommand::Output)
    }

    pub(crate) fn write_printable(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        self.enqueue(bytes, SessionLogCommand::Printable)
    }

    fn enqueue(
        &mut self,
        bytes: Vec<u8>,
        command: fn(Vec<u8>) -> SessionLogCommand,
    ) -> io::Result<()> {
        if self.state != TerminalSessionLogState::Logging || bytes.is_empty() {
            return Ok(());
        }
        if self.failure.lock().is_ok_and(|failure| failure.is_some()) {
            return Err(io::Error::other("terminal session log writer failed"));
        }

        if bytes.len() <= SESSION_LOG_CHUNK_BYTES {
            return self.try_send(command(bytes));
        }
        for chunk in bytes.chunks(SESSION_LOG_CHUNK_BYTES) {
            self.try_send(command(chunk.to_vec()))?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<PathBuf> {
        let sender = self.sender.take();
        if let Some(sender) = sender {
            sender
                .send(SessionLogCommand::Finish)
                .map_err(|_| io::Error::other("terminal session log writer stopped"))?;
        }
        let result = self.join_worker();
        let path = self
            .active_path
            .lock()
            .map(|path| path.clone())
            .unwrap_or_default();
        if result.is_ok() {
            Ok(path)
        } else {
            result.map(|()| path)
        }
    }

    fn send(&self, command: SessionLogCommand) -> io::Result<()> {
        self.sender
            .as_ref()
            .ok_or_else(|| io::Error::other("terminal session log writer stopped"))?
            .send(command)
            .map_err(|_| io::Error::other("terminal session log writer stopped"))
    }

    fn try_send(&self, command: SessionLogCommand) -> io::Result<()> {
        match self
            .sender
            .as_ref()
            .ok_or_else(|| io::Error::other("terminal session log writer stopped"))?
            .try_send(command)
        {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(io::Error::other(
                "terminal session log writer is overloaded",
            )),
            Err(TrySendError::Disconnected(_)) => {
                Err(io::Error::other("terminal session log writer stopped"))
            }
        }
    }

    fn join_worker(&mut self) -> io::Result<()> {
        self.sender.take();
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        worker
            .join()
            .map_err(|_| io::Error::other("terminal session log writer panicked"))?
    }

    fn cancel_worker(&mut self) {
        // The pane owns this writer task; teardown cancels only file output, never the terminal node.
        self.cancelled.store(true, Ordering::Release);
        self.sender.take();
        let _ = self.join_worker();
    }
}

impl Drop for TerminalSessionLog {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.cancel_worker();
        }
    }
}

fn run_session_log_writer(
    file: File,
    initial_file_bytes: u64,
    receiver: mpsc::Receiver<SessionLogCommand>,
    cancelled: Arc<AtomicBool>,
    bytes_written: Arc<AtomicU64>,
    include_control_sequences: bool,
    max_file_bytes: Option<u64>,
    rotation: LogRotationState,
    content_template: ParsedTerminalSessionLogTemplate,
    context: TerminalSessionLogContext,
) -> io::Result<()> {
    let mut writer = BoundedLogWriter::new(
        file,
        initial_file_bytes,
        max_file_bytes,
        bytes_written,
        rotation,
    );
    let mut printable_filter = None;
    let mut line_formatter = SessionLogLineFormatter::new(content_template, context)?;
    let mut flush_deadline = None;

    loop {
        let command = if writer.has_buffered_data() {
            // Check the original deadline before receiving so a busy queue cannot defer the flush.
            let now = Instant::now();
            let deadline = *flush_deadline.get_or_insert_with(|| now + SESSION_LOG_FLUSH_INTERVAL);
            if now >= deadline {
                writer.flush()?;
                continue;
            }
            match receiver.recv_timeout(deadline - now) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            flush_deadline = None;
            let Ok(command) = receiver.recv() else {
                break;
            };
            command
        };
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        match command {
            SessionLogCommand::Output(bytes) => {
                if include_control_sequences {
                    line_formatter.write(&mut writer, &bytes)?;
                } else {
                    let printable = printable_filter
                        .get_or_insert_with(PrintableTextFilter::default)
                        .filter(&bytes);
                    line_formatter.write(&mut writer, printable.as_bytes())?;
                }
            }
            SessionLogCommand::Printable(bytes) => line_formatter.write(&mut writer, &bytes)?,
            SessionLogCommand::Flush(acknowledge) => match writer.flush() {
                Ok(()) => {
                    let _ = acknowledge.send(true);
                }
                Err(error) => {
                    let _ = acknowledge.send(false);
                    return Err(error);
                }
            },
            SessionLogCommand::Finish => break,
        }
    }
    line_formatter.finish(&mut writer)?;
    writer.flush()
}

struct SessionLogLineFormatter {
    prefix: Vec<TerminalSessionLogTemplatePart>,
    suffix: Vec<TerminalSessionLogTemplatePart>,
    context: TerminalSessionLogContext,
    current_line_time: Option<DateTime<Local>>,
    pending_carriage_return: bool,
}

impl SessionLogLineFormatter {
    fn new(
        template: ParsedTerminalSessionLogTemplate,
        context: TerminalSessionLogContext,
    ) -> io::Result<Self> {
        let text_index = template
            .parts()
            .iter()
            .position(|part| {
                *part
                    == TerminalSessionLogTemplatePart::Variable(
                        TerminalSessionLogTemplateVariable::Text,
                    )
            })
            .ok_or_else(|| io::Error::other("terminal session log template has no text field"))?;
        Ok(Self {
            prefix: template.parts()[..text_index].to_vec(),
            suffix: template.parts()[text_index + 1..].to_vec(),
            context,
            current_line_time: None,
            pending_carriage_return: false,
        })
    }

    fn write(&mut self, writer: &mut BoundedLogWriter, content: &[u8]) -> io::Result<()> {
        if content.is_empty() {
            return Ok(());
        }
        let mut index = 0;
        if self.pending_carriage_return {
            if content.first() == Some(&b'\n') {
                self.finish_line(writer, b"\r\n")?;
                index = 1;
            } else if content.first() != Some(&b'\r') {
                // A bare CR returns to the current line; it must not start another template.
                writer.write_all(b"\r")?;
            }
            self.pending_carriage_return = false;
        }

        while index < content.len() {
            let next_break = content[index..]
                .iter()
                .position(|byte| matches!(*byte, b'\r' | b'\n'))
                .map(|offset| index + offset);
            let Some(line_break) = next_break else {
                self.write_text(writer, &content[index..])?;
                return Ok(());
            };
            self.write_text(writer, &content[index..line_break])?;
            if content[line_break] == b'\r' {
                if line_break + 1 >= content.len() {
                    self.pending_carriage_return = true;
                    return Ok(());
                }
                if content[line_break + 1] == b'\n' {
                    self.finish_line(writer, b"\r\n")?;
                    index = line_break + 2;
                } else {
                    // Repeated returns to column zero still belong to the same logical line.
                    if content[line_break + 1] != b'\r' {
                        writer.write_all(b"\r")?;
                    }
                    index = line_break + 1;
                }
            } else {
                self.finish_line(writer, b"\n")?;
                index = line_break + 1;
            }
        }
        Ok(())
    }

    fn write_text(&mut self, writer: &mut BoundedLogWriter, text: &[u8]) -> io::Result<()> {
        self.start_line(writer)?;
        writer.write_all(text)
    }

    fn start_line(&mut self, writer: &mut BoundedLogWriter) -> io::Result<()> {
        if self.current_line_time.is_some() {
            return Ok(());
        }
        let now = Local::now();
        write_template_parts(writer, &self.prefix, &self.context, &now)?;
        self.current_line_time = Some(now);
        Ok(())
    }

    fn finish_line(&mut self, writer: &mut BoundedLogWriter, ending: &[u8]) -> io::Result<()> {
        self.start_line(writer)?;
        let line_time = self.current_line_time.take().unwrap_or_else(Local::now);
        write_template_parts(writer, &self.suffix, &self.context, &line_time)?;
        writer.write_all(ending)
    }

    fn finish(&mut self, writer: &mut BoundedLogWriter) -> io::Result<()> {
        if self.pending_carriage_return {
            self.pending_carriage_return = false;
            self.finish_line(writer, b"\r")?;
        } else if let Some(line_time) = self.current_line_time.take() {
            write_template_parts(writer, &self.suffix, &self.context, &line_time)?;
        }
        Ok(())
    }
}

fn write_template_parts(
    writer: &mut BoundedLogWriter,
    parts: &[TerminalSessionLogTemplatePart],
    context: &TerminalSessionLogContext,
    now: &DateTime<Local>,
) -> io::Result<()> {
    for part in parts {
        match part {
            TerminalSessionLogTemplatePart::Literal(literal) => {
                writer.write_all(literal.as_bytes())?
            }
            TerminalSessionLogTemplatePart::Variable(variable) => {
                let value = template_variable_value(*variable, context, now);
                writer.write_all(value.as_bytes())?;
            }
        }
    }
    Ok(())
}

struct LogRotationState {
    policy: TerminalSessionLogSizeLimitPolicy,
    directory: PathBuf,
    base_file_name: String,
    next_part_index: usize,
    active_path: Arc<Mutex<PathBuf>>,
}

struct BoundedLogWriter {
    writer: BufWriter<File>,
    current_file_bytes: u64,
    max_bytes: Option<u64>,
    bytes_written: Arc<AtomicU64>,
    rotation: LogRotationState,
}

impl BoundedLogWriter {
    fn new(
        file: File,
        initial_file_bytes: u64,
        max_bytes: Option<u64>,
        bytes_written: Arc<AtomicU64>,
        rotation: LogRotationState,
    ) -> Self {
        Self {
            writer: BufWriter::new(file),
            current_file_bytes: initial_file_bytes,
            max_bytes,
            bytes_written,
            rotation,
        }
    }

    fn has_buffered_data(&self) -> bool {
        !self.writer.buffer().is_empty()
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.writer.flush()?;
        let (next_path, next_file) = open_next_rotated_log_file(
            &self.rotation.directory,
            &self.rotation.base_file_name,
            &mut self.rotation.next_part_index,
        )?;
        self.writer = BufWriter::new(next_file);
        self.current_file_bytes = 0;
        if let Ok(mut active_path) = self.rotation.active_path.lock() {
            *active_path = next_path;
        }
        Ok(())
    }

    fn write_chunk(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.writer.write_all(chunk)?;
        let len = chunk.len() as u64;
        self.current_file_bytes = self.current_file_bytes.saturating_add(len);
        self.bytes_written.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }
}

impl Write for BoundedLogWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let Some(max_bytes) = self.max_bytes else {
            self.write_chunk(buffer)?;
            return Ok(buffer.len());
        };
        match self.rotation.policy {
            TerminalSessionLogSizeLimitPolicy::Stop => {
                if self.current_file_bytes >= max_bytes {
                    return Err(io::Error::other(
                        "terminal session log reached its size limit",
                    ));
                }
                let remaining =
                    (max_bytes - self.current_file_bytes).min(buffer.len() as u64) as usize;
                if remaining < buffer.len() {
                    return Err(io::Error::other(
                        "terminal session log reached its size limit",
                    ));
                }
                self.write_chunk(buffer)?;
                Ok(buffer.len())
            }
            TerminalSessionLogSizeLimitPolicy::Rotate => {
                let mut slice = buffer;
                while !slice.is_empty() {
                    if self.current_file_bytes >= max_bytes {
                        self.rotate()?;
                    }
                    let available = (max_bytes - self.current_file_bytes) as usize;
                    if slice.len() <= available {
                        self.write_chunk(slice)?;
                        break;
                    }
                    if self.current_file_bytes > 0 && (slice.len() as u64) <= max_bytes {
                        // Start a fresh segment so normal writes stay intact instead of splitting mid-line.
                        self.rotate()?;
                        self.write_chunk(slice)?;
                        break;
                    }
                    self.write_chunk(&slice[..available])?;
                    slice = &slice[available..];
                }
                Ok(buffer.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

fn rotated_part_file_name(base_file_name: &str, part_index: usize) -> String {
    let path = Path::new(base_file_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("session");
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("log");
    format!("{stem}.part{part_index}.{extension}")
}

fn open_next_rotated_log_file(
    directory: &Path,
    base_file_name: &str,
    next_part_index: &mut usize,
) -> io::Result<(PathBuf, File)> {
    while *next_part_index <= MAX_ROTATED_LOG_PARTS {
        let candidate = rotated_part_file_name(base_file_name, *next_part_index);
        *next_part_index += 1;
        let path = directory.join(candidate);
        match open_log_file(&path, TerminalSessionLogFileMode::Unique) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a rotated terminal session log name",
    ))
}

fn create_log_file(
    directory: &Path,
    template: &ParsedTerminalSessionLogTemplate,
    context: &TerminalSessionLogContext,
    mode: TerminalSessionLogFileMode,
) -> io::Result<(PathBuf, File, u64)> {
    let file_name = render_log_file_name(template, context)?;
    match mode {
        TerminalSessionLogFileMode::Unique => {
            for suffix in 0..1000 {
                let candidate = unique_file_name(&file_name, suffix);
                let path = directory.join(candidate);
                match open_log_file(&path, TerminalSessionLogFileMode::Unique) {
                    Ok(file) => return Ok((path, file, 0)),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            }
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not allocate a unique terminal session log name",
            ))
        }
        TerminalSessionLogFileMode::Append | TerminalSessionLogFileMode::Overwrite => {
            let path = directory.join(file_name);
            let file = open_log_file(&path, mode)?;
            let initial_bytes = if mode == TerminalSessionLogFileMode::Append {
                file.metadata()?.len()
            } else {
                0
            };
            Ok((path, file, initial_bytes))
        }
    }
}

fn create_session_log_directory(
    root: &Path,
    template: &ParsedTerminalSessionLogDirectoryTemplate,
    context: &TerminalSessionLogContext,
) -> io::Result<PathBuf> {
    let now = Local::now();
    let mut directory = root.to_path_buf();
    for component_template in template.components() {
        let component = render_log_path_component(component_template, context, &now)?;
        directory.push(component);
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            }
            Ok(_) => {
                return Err(io::Error::other(
                    "terminal session log directory component is not a directory",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&directory)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(directory)
}

fn open_log_file(path: &Path, mode: TerminalSessionLogFileMode) -> io::Result<File> {
    if mode != TerminalSessionLogFileMode::Unique
        && let Ok(metadata) = fs::symlink_metadata(path)
        && !metadata.file_type().is_file()
    {
        // Append and overwrite must never follow a pre-existing link outside the log folder.
        return Err(io::Error::other(
            "terminal session log target is not a regular file",
        ));
    }
    let mut options = OpenOptions::new();
    match mode {
        TerminalSessionLogFileMode::Unique => {
            options.write(true).create_new(true);
        }
        TerminalSessionLogFileMode::Append => {
            options.append(true).create(true);
        }
        TerminalSessionLogFileMode::Overwrite => {
            options.write(true).create(true).truncate(true);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Existing append targets are tightened to the same private boundary as new logs.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn render_log_file_name(
    template: &ParsedTerminalSessionLogTemplate,
    context: &TerminalSessionLogContext,
) -> io::Result<String> {
    const MAX_LOG_FILE_NAME_CHARS: usize = 240;

    let now = Local::now();
    let mut file_name = render_log_path_component(template, context, &now)?;
    if file_name.is_empty()
        || matches!(file_name.as_str(), "." | "..")
        || file_name.ends_with(['.', ' '])
    {
        return Err(io::Error::other(
            "terminal session log template produced an invalid file name",
        ));
    }
    if !file_name.to_ascii_lowercase().ends_with(".log") {
        file_name.push_str(".log");
    }
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if file_name.chars().count() > MAX_LOG_FILE_NAME_CHARS || is_windows_reserved_file_stem(stem) {
        return Err(io::Error::other(
            "terminal session log template produced an invalid file name",
        ));
    }
    Ok(file_name)
}

fn render_log_path_component(
    template: &ParsedTerminalSessionLogTemplate,
    context: &TerminalSessionLogContext,
    now: &DateTime<Local>,
) -> io::Result<String> {
    const MAX_LOG_PATH_COMPONENT_CHARS: usize = 240;

    let mut component = String::new();
    for part in template.parts() {
        match part {
            TerminalSessionLogTemplatePart::Literal(literal) => component.push_str(literal),
            TerminalSessionLogTemplatePart::Variable(variable) => component.push_str(
                &sanitize_file_name_component(&template_variable_value(*variable, context, now)),
            ),
        }
    }
    if component.is_empty()
        || matches!(component.as_str(), "." | "..")
        || component.ends_with(['.', ' '])
        || component.chars().count() > MAX_LOG_PATH_COMPONENT_CHARS
        || is_windows_reserved_file_stem(&component)
    {
        return Err(io::Error::other(
            "terminal session log template produced an invalid path component",
        ));
    }
    Ok(component)
}

fn unique_file_name(file_name: &str, suffix: usize) -> String {
    if suffix == 0 {
        return file_name.to_string();
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("log");
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) => format!("{stem}-{suffix}.{extension}"),
        None => format!("{stem}-{suffix}"),
    }
}

fn sanitize_file_name_component(value: &str) -> String {
    const MAX_COMPONENT_CHARS: usize = 64;

    let mut sanitized = String::new();
    let mut previous_was_separator = false;
    for character in value.chars().take(MAX_COMPONENT_CHARS) {
        let replace = character.is_control()
            || character.is_whitespace()
            || matches!(
                character,
                '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
            );
        if replace {
            if !previous_was_separator {
                sanitized.push('_');
            }
            previous_was_separator = true;
        } else {
            sanitized.push(character);
            previous_was_separator = false;
        }
    }
    let sanitized = sanitized.trim_matches(['.', '_']);
    if sanitized.is_empty() {
        "unknown".to_string()
    } else {
        sanitized.to_string()
    }
}

fn is_windows_reserved_file_stem(stem: &str) -> bool {
    let stem = stem
        .split('.')
        .next()
        .unwrap_or(stem)
        .trim_end_matches(['.', ' '])
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
}

fn template_variable_value(
    variable: TerminalSessionLogTemplateVariable,
    context: &TerminalSessionLogContext,
    now: &DateTime<Local>,
) -> String {
    match variable {
        TerminalSessionLogTemplateVariable::Date => now.format("%Y-%m-%d").to_string(),
        TerminalSessionLogTemplateVariable::Time => now.format("%H-%M-%S").to_string(),
        TerminalSessionLogTemplateVariable::DateTime => {
            now.format("%Y-%m-%dT%H-%M-%S%:z").to_string()
        }
        TerminalSessionLogTemplateVariable::Timestamp => {
            now.format("%Y-%m-%d %H:%M:%S%.3f%:z").to_string()
        }
        TerminalSessionLogTemplateVariable::Session => context.session.clone(),
        TerminalSessionLogTemplateVariable::Host => context.host.clone(),
        TerminalSessionLogTemplateVariable::Username => context.username.clone(),
        TerminalSessionLogTemplateVariable::Protocol => context.protocol.clone(),
        TerminalSessionLogTemplateVariable::Text => String::new(),
    }
}

fn remove_expired_logs(directory: &Path, retention_days: u64) -> io::Result<()> {
    if retention_days == 0 {
        return Ok(());
    }
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(
            retention_days.saturating_mul(24 * 60 * 60),
        ))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    remove_expired_logs_before(directory, cutoff, 0)
}

fn remove_expired_logs_before(
    directory: &Path,
    cutoff: SystemTime,
    depth: usize,
) -> io::Result<()> {
    const MAX_SESSION_LOG_DIRECTORY_DEPTH: usize = 8;

    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_dir() && depth < MAX_SESSION_LOG_DIRECTORY_DEPTH {
            remove_expired_logs_before(&path, cutoff, depth + 1)?;
            continue;
        }
        if path.extension().and_then(|extension| extension.to_str()) != Some("log") {
            continue;
        }
        if !metadata.file_type().is_file() {
            continue;
        }
        if metadata.modified().is_ok_and(|modified| modified < cutoff) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(directory: &Path) -> TerminalSessionLogOptions {
        TerminalSessionLogOptions {
            directory: directory.to_path_buf(),
            directory_template: String::new(),
            include_control_sequences: false,
            retention_days: 30,
            allow_retention_cleanup: true,
            max_file_bytes: Some(1024),
            size_limit_policy: TerminalSessionLogSizeLimitPolicy::Stop,
            file_name_template: "{date}_{time}_{session}.log".to_string(),
            content_template: "{text}".to_string(),
            file_mode: TerminalSessionLogFileMode::Unique,
            context: TerminalSessionLogContext {
                session: "test".to_string(),
                host: "example.test".to_string(),
                username: "tester".to_string(),
                protocol: "ssh".to_string(),
            },
        }
    }

    #[test]
    fn printable_log_strips_split_ansi_and_skips_output_while_paused() {
        let directory = tempfile::tempdir().unwrap();
        let mut log = TerminalSessionLog::start(options(directory.path())).unwrap();

        log.write_output(b"plain \x1b[3".to_vec()).unwrap();
        log.write_output("1m红色\x1b[0m\r\nnext".as_bytes().to_vec())
            .unwrap();
        log.pause().unwrap();
        log.write_output(b"secret\n".to_vec()).unwrap();
        log.write_printable(b"hidden\n".to_vec()).unwrap();
        log.resume();
        log.write_output(b"\nafter\n".to_vec()).unwrap();
        log.write_printable("已分类\r\n".as_bytes().to_vec())
            .unwrap();
        let path = log.finish().unwrap();

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "plain 红色\r\nnext\nafter\n已分类\r\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn continuous_output_does_not_postpone_session_log_flush() {
        let directory = tempfile::tempdir().unwrap();
        let mut configured = options(directory.path());
        configured.include_control_sequences = true;
        let mut log = TerminalSessionLog::start(configured).unwrap();
        let path = log.status().path.unwrap();

        // Keep the stream active but well below the file buffer's capacity.
        let deadline = Instant::now() + Duration::from_secs(3);
        let prefix = b"tick\ntick\n";
        while fs::metadata(&path).unwrap().len() < prefix.len() as u64 && Instant::now() < deadline
        {
            log.write_output(b"tick\n".to_vec()).unwrap();
            thread::sleep(Duration::from_millis(25));
        }
        assert!(fs::read(&path).unwrap().starts_with(prefix));
        log.finish().unwrap();
    }

    #[test]
    fn log_size_limit_caps_bounded_files_and_allows_unlimited_writes() {
        let directory = tempfile::tempdir().unwrap();
        let mut bounded = options(directory.path());
        bounded.include_control_sequences = true;
        bounded.max_file_bytes = Some(4);
        let mut log = TerminalSessionLog::start(bounded).unwrap();
        let path = log.status().path.unwrap();
        log.write_output(b"abcdef".to_vec()).unwrap();
        assert!(log.finish().is_err());
        assert!(fs::metadata(path).unwrap().len() <= 4);

        let unlimited_dir = tempfile::tempdir().unwrap();
        let mut unlimited = options(unlimited_dir.path());
        unlimited.include_control_sequences = true;
        unlimited.max_file_bytes = None;
        let mut log = TerminalSessionLog::start(unlimited).unwrap();
        let content = vec![b'x'; 2048];
        log.write_output(content.clone()).unwrap();
        let path = log.finish().unwrap();
        assert_eq!(fs::read(path).unwrap(), content);
    }

    #[test]
    fn log_size_limit_rotates_into_numbered_parts_and_tracks_latest_path() {
        let directory = tempfile::tempdir().unwrap();
        let mut rotating = options(directory.path());
        rotating.include_control_sequences = true;
        rotating.max_file_bytes = Some(16);
        rotating.size_limit_policy = TerminalSessionLogSizeLimitPolicy::Rotate;
        rotating.file_name_template = "session.log".to_string();

        let mut log = TerminalSessionLog::start(rotating).unwrap();
        let initial_path = log.status().path.unwrap();
        assert_eq!(initial_path, directory.path().join("session.log"));

        log.write_output(b"line-0001\n".to_vec()).unwrap();
        log.write_output(b"line-0002\n".to_vec()).unwrap();
        log.write_output(b"line-0003\n".to_vec()).unwrap();
        // A single write larger than the per-file cap still splits cleanly across parts.
        log.write_output(b"0123456789abcdefghij".to_vec()).unwrap();

        let final_path = log.finish().unwrap();
        assert_eq!(final_path, directory.path().join("session.part4.log"));

        let expected_parts = [
            ("session.log", "line-0001\n"),
            ("session.part2.log", "line-0002\n"),
            ("session.part3.log", "line-0003\n012345"),
            ("session.part4.log", "6789abcdefghij"),
        ];
        for (name, expected) in expected_parts {
            let path = directory.path().join(name);
            let actual = fs::read_to_string(&path).unwrap();
            assert_eq!(actual, expected, "unexpected content in {name}");
            assert!(actual.len() <= 16);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }

        // Starting in Append mode when the target is already at the limit rotates immediately.
        let append_dir = tempfile::tempdir().unwrap();
        let full_target = append_dir.path().join("session.log");
        fs::write(&full_target, b"0123456789abcdef").unwrap();
        let mut append_rotating = options(append_dir.path());
        append_rotating.include_control_sequences = true;
        append_rotating.max_file_bytes = Some(16);
        append_rotating.size_limit_policy = TerminalSessionLogSizeLimitPolicy::Rotate;
        append_rotating.file_mode = TerminalSessionLogFileMode::Append;
        append_rotating.file_name_template = "session.log".to_string();

        let mut append_log = TerminalSessionLog::start(append_rotating).unwrap();
        assert_eq!(
            append_log.status().path.unwrap(),
            append_dir.path().join("session.part2.log")
        );
        append_log.write_output(b"next".to_vec()).unwrap();
        let append_final = append_log.finish().unwrap();
        assert_eq!(append_final, append_dir.path().join("session.part2.log"));
        assert_eq!(
            fs::read_to_string(&full_target).unwrap(),
            "0123456789abcdef"
        );
        assert_eq!(fs::read_to_string(&append_final).unwrap(), "next");
    }

    #[test]
    fn starting_log_removes_only_expired_log_files() {
        let directory = tempfile::tempdir().unwrap();
        let expired = directory.path().join("expired.log");
        let nested_directory = directory.path().join("session");
        let nested_expired = nested_directory.join("expired.log");
        let unrelated = directory.path().join("notes.txt");
        fs::create_dir(&nested_directory).unwrap();
        fs::write(&expired, b"old").unwrap();
        fs::write(&nested_expired, b"old").unwrap();
        fs::write(&unrelated, b"keep").unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
        File::options()
            .write(true)
            .open(&expired)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old_time))
            .unwrap();
        File::options()
            .write(true)
            .open(&nested_expired)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old_time))
            .unwrap();

        let mut retention_options = options(directory.path());
        retention_options.retention_days = 1;
        let log = TerminalSessionLog::start(retention_options).unwrap();
        log.finish().unwrap();

        assert!(!expired.exists());
        assert!(!nested_expired.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn starting_log_without_cleanup_preserves_expired_logs() {
        let directory = tempfile::tempdir().unwrap();
        let nested_directory = directory.path().join("nested");
        fs::create_dir(&nested_directory).unwrap();
        let unrelated = directory.path().join("external.log");
        let nested_unrelated = nested_directory.join("external.log");
        let old_time = SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
        for path in [&unrelated, &nested_unrelated] {
            fs::write(path, b"external log").unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(old_time))
                .unwrap();
        }

        let mut configured = options(directory.path());
        configured.retention_days = 1;
        configured.allow_retention_cleanup = false;
        let mut log = TerminalSessionLog::start(configured).unwrap();
        log.write_output(b"session output\n".to_vec()).unwrap();
        let path = log.finish().unwrap();

        assert_eq!(fs::read(&unrelated).unwrap(), b"external log");
        assert_eq!(fs::read(&nested_unrelated).unwrap(), b"external log");
        assert_eq!(fs::read(path).unwrap(), b"session output\n");
    }

    #[test]
    fn directory_template_creates_nested_session_log_path() {
        let directory = tempfile::tempdir().unwrap();
        let mut configured = options(directory.path());
        configured.directory_template = "{session}/{date}".to_string();

        let log = TerminalSessionLog::start(configured).unwrap();
        let path = log.status().path.unwrap();
        log.finish().unwrap();

        assert_eq!(
            path.parent().and_then(Path::parent).and_then(Path::parent),
            Some(directory.path())
        );
        assert_eq!(
            path.parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .and_then(|name| name.to_str()),
            Some("test")
        );
    }

    #[test]
    fn content_template_formats_complete_and_split_lines() {
        let directory = tempfile::tempdir().unwrap();
        let mut configured = options(directory.path());
        configured.content_template = "{protocol}:{text} [{session}]".to_string();
        let mut log = TerminalSessionLog::start(configured).unwrap();

        log.write_output(b"first\r".to_vec()).unwrap();
        // An idle flush must expose the text without resolving a split CRLF or closing the line.
        let path = log.status().path.unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while fs::metadata(&path).unwrap().len() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "ssh:first");

        log.write_output(b"\nsec".to_vec()).unwrap();
        log.write_output(b"ond".to_vec()).unwrap();
        let path = log.finish().unwrap();

        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "ssh:first [test]\r\nssh:second [test]"
        );
    }

    #[test]
    fn content_template_preserves_carriage_return_semantics_across_chunks() {
        for (input, expected) in [
            (
                "first\r\r\nsecond\r\n",
                "serial:first [test]\r\nserial:second [test]\r\n",
            ),
            ("first\r\r\r\n", "serial:first [test]\r\n"),
            (
                "first\r\n\r\nsecond",
                "serial:first [test]\r\nserial: [test]\r\nserial:second [test]",
            ),
            ("old\rnew\r\n", "serial:old\rnew [test]\r\n"),
            ("first\r\r", "serial:first [test]\r"),
            ("first\nsecond", "serial:first [test]\nserial:second [test]"),
        ] {
            for split in 0..=input.len() {
                let directory = tempfile::tempdir().unwrap();
                let mut configured = options(directory.path());
                configured.context.protocol = "serial".to_string();
                configured.content_template = "{protocol}:{text} [{session}]".to_string();
                let mut log = TerminalSessionLog::start(configured).unwrap();

                log.write_output(input.as_bytes()[..split].to_vec())
                    .unwrap();
                // A control-only chunk leaves no printable bytes and must not resolve a pending CR.
                log.write_output(b"\x1b[0m".to_vec()).unwrap();
                log.write_output(input.as_bytes()[split..].to_vec())
                    .unwrap();
                let path = log.finish().unwrap();

                assert_eq!(
                    fs::read(path).unwrap(),
                    expected.as_bytes(),
                    "input {input:?}, split {split}"
                );
            }
        }
    }

    #[test]
    fn append_and_overwrite_modes_use_the_rendered_file_name() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ssh_test.log");
        fs::write(&path, b"existing\n").unwrap();
        let mut configured = options(directory.path());
        configured.file_name_template = "{protocol}_{session}.log".to_string();
        configured.file_mode = TerminalSessionLogFileMode::Append;
        let mut append = TerminalSessionLog::start(configured.clone()).unwrap();
        append.write_output(b"appended\n".to_vec()).unwrap();
        append.finish().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "existing\nappended\n");

        configured.file_mode = TerminalSessionLogFileMode::Overwrite;
        let mut overwrite = TerminalSessionLog::start(configured).unwrap();
        overwrite.write_output(b"replacement\n".to_vec()).unwrap();
        overwrite.finish().unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "replacement\n");
    }

    #[test]
    fn file_name_sanitizes_traversal_and_rejects_windows_device_names() {
        let directory = tempfile::tempdir().unwrap();
        let mut configured = options(directory.path());
        configured.file_name_template = "{session}.log".to_string();
        configured.context.session = "../../production host".to_string();

        let log = TerminalSessionLog::start(configured).unwrap();
        let path = log.status().path.unwrap();
        log.finish().unwrap();

        assert_eq!(path.parent(), Some(directory.path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("production_host.log")
        );

        let mut device_name = options(directory.path());
        device_name.file_name_template = "CON.extra".to_string();
        assert!(TerminalSessionLog::start(device_name).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn overwrite_mode_rejects_symbolic_link_targets() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let protected = directory.path().join("protected.txt");
        let link = directory.path().join("ssh_test.log");
        fs::write(&protected, b"keep").unwrap();
        symlink(&protected, &link).unwrap();
        let mut configured = options(directory.path());
        configured.file_name_template = "{protocol}_{session}.log".to_string();
        configured.file_mode = TerminalSessionLogFileMode::Overwrite;

        assert!(TerminalSessionLog::start(configured).is_err());
        assert_eq!(fs::read(&protected).unwrap(), b"keep");

        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), directory.path().join("test")).unwrap();
        let mut nested = options(directory.path());
        nested.directory_template = "{session}".to_string();
        assert!(TerminalSessionLog::start(nested).is_err());
    }
}
