//! The parser owns the only active feed. Dropping it is the ordered pause/stop barrier.
use super::{
    TerminalRecordingOptions, TerminalRecordingState, TerminalRecordingStatus, valid_size,
};
use std::{
    fs::File,
    io::{self, BufWriter, Seek, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

const WINDOW: Duration = Duration::from_millis(16);
const BLOCK: usize = 64 * 1024;
const QUEUE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Clock {
    active: Option<Instant>,
    elapsed: Duration,
    initial: Option<(usize, usize)>,
    current: Option<(usize, usize)>,
}
impl Clock {
    fn elapsed(&self) -> Duration {
        self.elapsed + self.active.map_or(Duration::ZERO, |at| at.elapsed())
    }
}

#[derive(Default)]
struct Shared {
    clock: Mutex<Clock>,
    count: AtomicUsize,
    queued: AtomicUsize,
    failed: AtomicBool,
    discarded: AtomicBool,
}
enum Frame {
    Data(Duration, u8, Zeroizing<Vec<u8>>),
    Boundary,
}
struct Producer {
    tx: SyncSender<Frame>,
    shared: Arc<Shared>,
}
impl Producer {
    fn send(&self, frame: Frame) {
        let bytes = match &frame {
            Frame::Data(_, _, v) => v.capacity(),
            Frame::Boundary => 0,
        };
        let used = self.shared.queued.fetch_add(bytes, Ordering::Relaxed);
        // Never wait on the terminal grid lock or sacrifice the live connection.
        // Once interrupted, only the contiguous, successfully written prefix is exportable.
        if used.saturating_add(bytes) > QUEUE_BYTES || self.tx.try_send(frame).is_err() {
            self.shared.queued.fetch_sub(bytes, Ordering::Relaxed);
            self.shared.failed.store(true, Ordering::Release);
        }
    }
}

pub struct RecordingFeed {
    producer: Producer,
    start: Option<Instant>,
    base: Duration,
    pending: Option<(Duration, Zeroizing<Vec<u8>>)>,
}
impl RecordingFeed {
    pub fn install(slot: &mut Option<Self>, next: Option<Self>, cols: usize, rows: usize) {
        drop(slot.take());
        if let Some(mut feed) = next {
            let now = Instant::now();
            {
                let mut clock = feed.producer.shared.clock.lock().unwrap();
                clock.active = Some(now);
                clock.initial.get_or_insert((cols, rows));
                clock.current.get_or_insert((cols, rows));
                feed.base = clock.elapsed;
            }
            feed.start = Some(now);
            feed.resize(cols, rows);
            *slot = Some(feed);
        }
    }
    pub fn enabled(&self) -> bool {
        !self.producer.shared.failed.load(Ordering::Acquire)
            && !self.producer.shared.discarded.load(Ordering::Acquire)
    }
    fn at(&self) -> Duration {
        self.base + self.start.unwrap().elapsed()
    }
    fn flush(&mut self) {
        if let Some((at, data)) = self.pending.take()
            && self.enabled()
        {
            self.producer.send(Frame::Data(at, b'o', data));
        }
    }
    pub fn output(&mut self, bytes: &[u8]) {
        if bytes.is_empty() || !self.enabled() {
            return;
        }
        let at = self.at();
        self.producer.shared.count.fetch_add(1, Ordering::Relaxed);
        for part in bytes.chunks(BLOCK) {
            if self.pending.as_ref().is_some_and(|(time, data)| {
                at.saturating_sub(*time) >= WINDOW || data.len() + part.len() > BLOCK
            }) {
                self.flush();
            }
            if !self.enabled() {
                break;
            }
            let (_, data) = self
                .pending
                .get_or_insert_with(|| (at, Zeroizing::new(Vec::new())));
            data.extend_from_slice(part);
        }
    }
    pub fn output_owned(&mut self, mut data: Vec<u8>) -> Vec<u8> {
        if data.is_empty() || !self.enabled() {
            return Vec::new();
        }
        if data.capacity() > BLOCK || self.pending.is_some() {
            self.output(&data);
            zeroize::Zeroize::zeroize(&mut data);
            data
        } else {
            self.producer.shared.count.fetch_add(1, Ordering::Relaxed);
            self.pending = Some((self.at(), Zeroizing::new(data)));
            Vec::new()
        }
    }
    pub fn resize(&mut self, cols: usize, rows: usize) {
        if !self.enabled() {
            return;
        }
        let size = (cols, rows);
        if self
            .producer
            .shared
            .clock
            .lock()
            .unwrap()
            .current
            .replace(size)
            == Some(size)
        {
            return;
        }
        self.flush();
        if !valid_size(cols, rows) {
            self.producer.shared.failed.store(true, Ordering::Release);
            return;
        }
        self.event(b'r', format!("{cols}x{rows}").into_bytes());
    }
    fn event(&mut self, kind: u8, data: Vec<u8>) {
        self.flush();
        if self.enabled() {
            self.producer.shared.count.fetch_add(1, Ordering::Relaxed);
            self.producer
                .send(Frame::Data(self.at(), kind, Zeroizing::new(data)));
        }
    }
}
impl Drop for RecordingFeed {
    fn drop(&mut self) {
        if self.start.is_none() {
            return;
        }
        let elapsed = self.at();
        self.flush();
        if self.enabled() {
            self.producer.send(Frame::Boundary);
        }
        let mut clock = self.producer.shared.clock.lock().unwrap();
        clock.elapsed = elapsed;
        clock.active = None;
    }
}

pub struct TerminalRecorder {
    producer: Producer,
    inline: Option<RecordingFeed>,
    state: TerminalRecordingState,
    capture_input: bool,
    size: (usize, usize),
    worker: Option<JoinHandle<io::Result<RecordedCast>>>,
}

impl TerminalRecorder {
    pub fn try_live(
        cols: usize,
        rows: usize,
        options: TerminalRecordingOptions,
    ) -> io::Result<Self> {
        if !valid_size(cols, rows) {
            return Err(io::Error::other("invalid recording dimensions"));
        }
        let file = tempfile::tempfile()?;
        let (tx, rx) = mpsc::sync_channel(4096);
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        let capture_input = options.capture_input;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let worker = std::thread::Builder::new()
            .name("terminal-cast-writer".into())
            .spawn(move || {
                let result = write_cast(file, rx, &state, options, timestamp);
                if result.is_err() {
                    state.failed.store(true, Ordering::Release);
                }
                result
            })?;
        Ok(Self {
            producer: Producer { tx, shared },
            inline: None,
            state: TerminalRecordingState::Recording,
            capture_input,
            size: (cols, rows),
            worker: Some(worker),
        })
    }
    pub fn start(cols: usize, rows: usize, options: TerminalRecordingOptions) -> Self {
        let mut r = Self::try_live(cols, rows, options).expect("create terminal recording");
        let feed = r.feed();
        RecordingFeed::install(&mut r.inline, Some(feed), cols, rows);
        r
    }
    pub fn feed(&self) -> RecordingFeed {
        RecordingFeed {
            producer: Producer {
                tx: self.producer.tx.clone(),
                shared: self.producer.shared.clone(),
            },
            start: None,
            base: Duration::ZERO,
            pending: None,
        }
    }
    pub fn interrupted(&self) -> bool {
        self.producer.shared.failed.load(Ordering::Acquire)
    }
    pub fn status(&self) -> TerminalRecordingStatus {
        TerminalRecordingStatus {
            state: self.state,
            elapsed: self.producer.shared.clock.lock().unwrap().elapsed(),
            event_count: self.producer.shared.count.load(Ordering::Relaxed),
        }
    }
    pub fn set_live_paused(&mut self, paused: bool) {
        self.state = if paused {
            TerminalRecordingState::Paused
        } else {
            TerminalRecordingState::Recording
        };
    }
    pub fn pause(&mut self) {
        self.inline.take();
        self.set_live_paused(true);
    }
    pub fn resume(&mut self) {
        if self.state != TerminalRecordingState::Paused {
            return;
        }
        let feed = self.feed();
        RecordingFeed::install(&mut self.inline, Some(feed), self.size.0, self.size.1);
        self.set_live_paused(false);
    }
    pub fn record_output(&mut self, bytes: &[u8]) {
        if let Some(feed) = &mut self.inline {
            feed.output(bytes);
        }
    }
    pub fn captures_input(&self) -> bool {
        self.capture_input && self.state == TerminalRecordingState::Recording
    }
    pub fn record_input(&mut self, data: &str) {
        if self.captures_input()
            && !data.is_empty()
            && let Some(feed) = &mut self.inline
        {
            feed.event(b'i', data.as_bytes().to_vec());
        }
    }
    pub fn record_resize(&mut self, cols: usize, rows: usize) {
        self.size = (cols, rows);
        if let Some(feed) = &mut self.inline {
            feed.resize(cols, rows);
        }
    }
    pub fn finish(mut self) -> PendingCast {
        self.inline.take();
        PendingCast(self.worker.take().unwrap())
    }
    pub fn stop(self) -> String {
        self.finish()
            .wait()
            .and_then(|mut file| file.content(usize::MAX))
            .expect("finish terminal recording")
    }
}
impl Drop for TerminalRecorder {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.producer
                .shared
                .discarded
                .store(true, Ordering::Release);
        }
    }
}
pub struct PendingCast(JoinHandle<io::Result<RecordedCast>>);
impl PendingCast {
    pub fn wait(self) -> io::Result<RecordedCast> {
        self.0
            .join()
            .map_err(|_| io::Error::other("recording writer stopped"))?
    }
}

pub struct RecordedCast {
    body: File,
    header: Zeroizing<Vec<u8>>,
    pub bytes: u64,
    pub interrupted: bool,
}
impl RecordedCast {
    fn copy(&mut self, mut out: impl Write) -> io::Result<()> {
        self.body.rewind()?;
        out.write_all(&self.header)?;
        io::copy(&mut self.body, &mut out)?;
        out.flush()
    }
    pub fn content(&mut self, limit: usize) -> io::Result<String> {
        if self.interrupted || self.bytes > limit as u64 {
            return Err(io::Error::other("recording incomplete or over limit"));
        }
        let mut bytes = Vec::with_capacity(self.bytes as usize);
        self.copy(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_| io::Error::other("invalid recording text"))
    }
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        let mut target =
            tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
        self.copy(target.as_file_mut())?;
        target.as_file().sync_all()?;
        target.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

fn write_event(out: &mut impl Write, at: Duration, kind: u8, data: &str) -> io::Result<()> {
    write!(out, "[{:.6},\"{}\",", at.as_secs_f64(), kind as char)?;
    serde_json::to_writer(&mut *out, data)?;
    out.write_all(b"]\n")
}

fn write_cast(
    file: File,
    rx: mpsc::Receiver<Frame>,
    shared: &Shared,
    options: TerminalRecordingOptions,
    timestamp: u64,
) -> io::Result<RecordedCast> {
    let mut out = BufWriter::with_capacity(BLOCK, file);
    let writing = (|| -> io::Result<()> {
        let mut tail = Zeroizing::new(Vec::new());
        let mut last = Duration::ZERO;
        for frame in rx {
            if shared.discarded.load(Ordering::Acquire) {
                return Err(io::Error::other("recording discarded"));
            }
            let Frame::Data(at, kind, data) = frame else {
                if !tail.is_empty() {
                    write_event(&mut out, last, b'o', "\u{fffd}")?;
                    tail.clear();
                }
                continue;
            };
            shared.queued.fetch_sub(data.capacity(), Ordering::Relaxed);
            last = at;
            if kind != b'o' {
                write_event(&mut out, at, kind, &String::from_utf8_lossy(&data))?;
                continue;
            }
            let bytes = if tail.is_empty() {
                data
            } else {
                let mut joined = std::mem::take(&mut tail);
                joined.extend_from_slice(&data);
                joined
            };
            // Retain only an incomplete scalar, not invalid bytes earlier in the block.
            let mut end = bytes.len();
            for i in (bytes.len().saturating_sub(3)..bytes.len()).rev() {
                if bytes[i] & 0xc0 != 0x80 {
                    if std::str::from_utf8(&bytes[i..]).is_err_and(|e| e.error_len().is_none()) {
                        end = i;
                    }
                    break;
                }
            }
            tail.extend_from_slice(&bytes[end..]);
            if end > 0 {
                write_event(&mut out, at, kind, &String::from_utf8_lossy(&bytes[..end]))?;
            }
        }
        if !tail.is_empty() {
            write_event(&mut out, last, b'o', "\u{fffd}")?;
        }
        out.flush()
    })();
    let (mut body, buffered) = out.into_parts();
    if let Ok(mut bytes) = buffered {
        zeroize::Zeroize::zeroize(&mut bytes);
    }
    if let Err(error) = writing {
        if shared.discarded.load(Ordering::Acquire) {
            return Err(error);
        }
        shared.failed.store(true, Ordering::Release);
        // A failed write can leave a partial JSON line. Only export complete
        // frames; the caller reports the interruption separately from success.
        use std::io::{Read, SeekFrom};
        let mut end = body.metadata()?.len();
        let mut buffer = Zeroizing::new(vec![0; BLOCK]);
        loop {
            if end == 0 {
                return Err(error);
            }
            let start = end.saturating_sub(BLOCK as u64);
            let bytes = &mut buffer[..(end - start) as usize];
            body.seek(SeekFrom::Start(start))?;
            body.read_exact(bytes)?;
            if let Some(i) = bytes.iter().rposition(|&b| b == b'\n') {
                body.set_len(start + i as u64 + 1)?;
                break;
            }
            end = start;
        }
    }
    let clock = shared.clock.lock().unwrap();
    let (cols, rows) = clock
        .initial
        .ok_or_else(|| io::Error::other("recording did not start"))?;
    let duration = clock.elapsed().as_secs_f64();
    drop(clock);
    let mut header = serde_json::json!({"version":2,"width":cols,"height":rows,"timestamp":timestamp,"duration":duration,"env":{"TERM":"xterm-256color"}});
    if let Some(title) = options.title.filter(|s| !s.is_empty()) {
        header["title"] = title.into();
    }
    if let Some(theme) = options.theme {
        header["theme"] = serde_json::json!({"fg":theme.fg,"bg":theme.bg,"palette":theme.palette});
    }
    let mut header = Zeroizing::new(serde_json::to_vec(&header)?);
    header.push(b'\n');
    let bytes = body.metadata()?.len() + header.len() as u64;
    Ok(RecordedCast {
        body,
        header,
        bytes,
        interrupted: shared.failed.load(Ordering::Acquire),
    })
}
